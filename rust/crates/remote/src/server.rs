//! O servidor, que só existe enquanto o controle remoto está ligado: as portas, as conexões e o que elas usam.

use std::{
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, anyhow};
use hyper::{server::conn::http1, service::service_fn, upgrade::OnUpgrade};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde_json::Value;
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
    task::JoinSet,
};

use crate::{
    Core,
    clients::Clients,
    feed::{self, Snapshot},
    gate::{Gate, Slot},
    http,
    limiter::Limiter,
    net, ws,
};

/// Os prazos. Os testes encurtam.
#[derive(Clone, Copy)]
pub struct Timings {
    /// Cabeçalhos de um pedido, e conexão parada entre pedidos.
    pub header: Duration,
    /// Quanto uma conexão pode viver sem provar um token.
    pub pre_auth: Duration,
    /// O primeiro recado do WebSocket.
    pub socket_auth: Duration,
    pub heartbeat: Duration,
    /// Espera pelo "sim" no computador.
    pub approval: Duration,
}

impl Default for Timings {
    fn default() -> Self {
        Self {
            header: Duration::from_secs(10),
            pre_auth: Duration::from_secs(60),
            socket_auth: Duration::from_secs(5),
            heartbeat: Duration::from_secs(20),
            approval: Duration::from_secs(120),
        }
    }
}

pub struct Limiters {
    pub pair: Limiter,
    pub auth: Limiter,
    /// Por aparelho: um cliente desgovernado (ou com token roubado) é freado.
    pub device: Limiter,
}

pub struct Server {
    pub core: Arc<Core>,
    pub web: PathBuf,
    pub times: Timings,
    pub clients: Arc<Clients>,
    pub limiters: Limiters,
    /// Um pareamento espera o "sim" por vez.
    pub pairing: AtomicBool,
    gate: Gate,
    feed: mpsc::Sender<Snapshot>,
}

/// Uma conexão TCP.
pub struct Conn {
    pub ip: std::net::IpAddr,
    pub slot: Slot,
    /// Pedidos esperando o computador: enquanto houver, a conexão não é cortada.
    pub held: AtomicUsize,
    pub upgrade: Mutex<Option<(OnUpgrade, std::net::IpAddr)>>,
}

pub struct Running {
    pub server: Arc<Server>,
    pub listening: Vec<SocketAddr>,
    tasks: JoinSet<()>,
}

impl Running {
    /// Escuta em todos os endereços, ou em nenhum.
    pub async fn start(
        core: Arc<Core>,
        web: PathBuf,
        times: Timings,
        hosts: &[Ipv4Addr],
        mut port: u16,
    ) -> Result<Self> {
        let mut listeners = Vec::new();
        for host in hosts {
            let listener = TcpListener::bind((*host, port)).await.map_err(|e| match e.kind() {
                std::io::ErrorKind::AddrInUse => anyhow!("A porta {port} já está em uso. Escolha outra."),
                std::io::ErrorKind::PermissionDenied => anyhow!("Sem permissão para usar a porta {port}."),
                _ => anyhow!(e).context(format!("Não deu para escutar em {host}:{port}")),
            })?;
            port = listener.local_addr().context("Sem endereço local")?.port();
            listeners.push(listener);
        }
        let (feed, asks) = mpsc::channel(16);
        let clients = Arc::new(Clients::default());
        let server = Arc::new(Server {
            core: core.clone(),
            web,
            times,
            clients: clients.clone(),
            limiters: Limiters {
                pair: Limiter::new(6, 60_000, 5 * 60_000),
                auth: Limiter::new(10, 60_000, 5 * 60_000),
                device: Limiter::new(600, 60_000, 30_000),
            },
            pairing: AtomicBool::new(false),
            gate: Gate::default(),
            feed,
        });
        let mut tasks = JoinSet::new();
        // Escuta antes de abrir as portas: nada que acontecer depois se perde.
        tasks.spawn(feed::run(core.hub.clone(), core.hub.listen(), asks, clients));
        let listening = listeners.iter().filter_map(|l| l.local_addr().ok()).collect();
        for listener in listeners {
            tasks.spawn(accept(server.clone(), listener));
        }
        Ok(Self { server, listening, tasks })
    }

    /// Fecha as portas e derruba as conexões.
    pub async fn stop(mut self) {
        self.tasks.shutdown().await;
    }
}

impl Server {
    pub async fn snapshot(&self) -> Result<Value> {
        let (reply, answer) = oneshot::channel();
        self.feed.send(reply).await.context("O controle remoto está desligando")?;
        answer.await.context("O controle remoto está desligando")?
    }
}

async fn accept(server: Arc<Server>, listener: TcpListener) {
    // As conexões são filhas desta tarefa: parar o servidor derruba todas.
    let mut open = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, peer)) => {
                    let ip = peer.ip().to_canonical();
                    if net::peer_allowed(ip)
                        && let Some(slot) = server.gate.accept(ip)
                    {
                        let conn = Conn { ip, slot, held: AtomicUsize::new(0), upgrade: Mutex::default() };
                        open.spawn(connection(server.clone(), stream, Arc::new(conn)));
                    }
                }
                Err(e) => {
                    crate::refusal::log(&format!("erro ao aceitar conexão: {e}"));
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            },
            Some(_) = open.join_next() => {}
        }
    }
}

async fn connection(server: Arc<Server>, stream: TcpStream, conn: Arc<Conn>) {
    tokio::select! {
        () = talk(&server, stream, &conn) => {}
        () = idle_cut(&server, &conn) => {}
    }
}

/// Termina quando a conexão passou tempo demais sem se identificar.
async fn idle_cut(server: &Server, conn: &Conn) {
    let mut was_held = false;
    loop {
        tokio::time::sleep(server.times.pre_auth).await;
        if conn.slot.is_authed() {
            return std::future::pending().await;
        }
        let held = conn.held.load(Ordering::SeqCst) > 0;
        // Depois de esperar o computador, ainda há uma janela para a resposta sair.
        if !held && !was_held {
            return;
        }
        was_held = held;
    }
}

async fn talk(server: &Arc<Server>, stream: TcpStream, conn: &Arc<Conn>) {
    let service = service_fn(|request| {
        let (server, conn) = (server.clone(), conn.clone());
        async move { Ok::<_, std::convert::Infallible>(http::handle(&server, &conn, request).await) }
    });
    let served = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(server.times.header)
        .max_buf_size(64 * 1024)
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades()
        .await;
    // Erros daqui são do outro lado (conexão cortada, pedido malformado): não há o que fazer.
    drop(served);
    let upgrade = conn.upgrade.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
    if let Some((upgrade, ip)) = upgrade
        && let Ok(upgraded) = upgrade.await
    {
        ws::serve(server, conn, ip, TokioIo::new(upgraded)).await;
    }
}
