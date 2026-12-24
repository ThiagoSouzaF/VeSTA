//! O processo `ai-memory serve`: um por pasta de dados, iniciado só quando alguém precisa. O VeSTA encerra apenas o
//! que ele mesmo iniciou nesta execução.

use std::{
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, bail};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Child,
};
use vesta_contract::{memory::Endpoint, new_id};
use vesta_proc::Job;

use crate::lock::{self, Identity};

struct Running {
    /// `None`: servidor adotado, que não é filho desta execução.
    child: Option<Child>,
    /// Leva o servidor junto se o VeSTA cair.
    _job: Option<Job>,
    endpoint: Endpoint,
}

#[derive(Default)]
struct State {
    running: Option<Running>,
}

pub struct Server {
    pub exe: PathBuf,
    pub dir: PathBuf,
    state: tokio::sync::Mutex<State>,
    /// O VeSTA está fechando: quem espera o servidor abrir desiste.
    stopped: AtomicBool,
}

fn endpoint(identity: &Identity) -> Endpoint {
    Endpoint { url: format!("{}/mcp", identity.url()), token: identity.token.clone() }
}

async fn healthy(http: &reqwest::Client, identity: &Identity) -> bool {
    let request = http
        .get(format!("{}/admin/profile/status", identity.url()))
        .bearer_auth(&identity.token)
        .timeout(Duration::from_millis(1500));
    request.send().await.is_ok_and(|r| r.status().is_success())
}

/// Guarda o fim do que o servidor escreve, para explicar uma falha.
fn collect(pipe: Option<impl AsyncRead + Unpin + Send + 'static>, log: Arc<Mutex<String>>) {
    let Some(mut pipe) = pipe else { return };
    tokio::spawn(async move {
        let mut chunk = [0; 2048];
        while let Ok(n @ 1..) = pipe.read(&mut chunk).await {
            let mut log = log.lock().unwrap_or_else(|p| p.into_inner());
            log.push_str(&String::from_utf8_lossy(&chunk[..n]));
            let mut cut = log.len().saturating_sub(6000);
            while !log.is_char_boundary(cut) {
                cut += 1;
            }
            log.drain(..cut);
        }
    });
}

impl Server {
    pub fn new(exe: PathBuf, dir: PathBuf) -> Self {
        Self { exe, dir, state: Default::default(), stopped: AtomicBool::new(false) }
    }

    /// Um servidor que já existe (testes com um servidor falso).
    #[cfg(test)]
    pub fn at(dir: PathBuf, fixed: Endpoint) -> Self {
        let state = State { running: Some(Running { child: None, _job: None, endpoint: fixed }) };
        Self {
            exe: "ai-memory-ausente.exe".into(),
            dir,
            state: tokio::sync::Mutex::new(state),
            stopped: AtomicBool::new(false),
        }
    }

    /// O endereço do servidor, iniciando-o se preciso. `true` quando ele acabou de ficar disponível.
    pub async fn ensure(&self, http: &reqwest::Client) -> Result<(Endpoint, bool)> {
        let mut state = self.state.lock().await;
        if self.stopped.load(Ordering::Relaxed) {
            bail!("A memória foi encerrada");
        }
        if let Some(running) = &mut state.running
            && running.child.as_mut().is_none_or(|c| matches!(c.try_wait(), Ok(None)))
        {
            return Ok((running.endpoint.clone(), false));
        }
        let running = self.start(http).await?;
        let found = running.endpoint.clone();
        state.running = Some(running);
        Ok((found, true))
    }

    async fn start(&self, http: &reqwest::Client) -> Result<Running> {
        std::fs::create_dir_all(&self.dir)?;
        let config = self.dir.join("config.toml");
        // A busca por texto funciona sem internet, sem baixar modelo nem chamar nuvem.
        if !config.exists() {
            std::fs::write(&config, "embedding_provider = \"none\"\nlog_level = \"warn\"\n")?;
        }
        let saved = Identity::read(&self.dir);
        let responds = match &saved {
            Some(identity) => healthy(http, identity).await,
            None => false,
        };
        let held = lock::reclaim(&self.dir, responds, lock::image_of).await;
        if held.adopted.is_some()
            && let Some(identity) = &saved
        {
            return Ok(Running { child: None, _job: None, endpoint: endpoint(identity) });
        }
        if let Some(pid) = held.kill {
            lock::kill(pid).await;
        }
        let identity = self.identity(saved).await?;
        identity.write(&self.dir)?;
        self.spawn(http, &identity).await
    }

    /// A porta e o token de antes; só muda de porta se a antiga estiver ocupada.
    async fn identity(&self, saved: Option<Identity>) -> Result<Identity> {
        if let Some(identity) = &saved {
            // O servidor anterior pode ainda estar soltando a porta.
            for _ in 0..12 {
                if TcpListener::bind(("127.0.0.1", identity.port)).is_ok() {
                    return Ok(identity.clone());
                }
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        }
        let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
        let token = saved.map_or_else(|| format!("{}{}", new_id(), new_id()).replace('-', ""), |i| i.token);
        Ok(Identity { port, token })
    }

    async fn spawn(&self, http: &reqwest::Client, identity: &Identity) -> Result<Running> {
        // Só na própria máquina, e com token para outros processos locais não entrarem.
        let mut child = vesta_proc::command(&self.exe)
            .arg("--data-dir")
            .arg(&self.dir)
            .args(["serve", "--transport", "http", "--bind", &format!("127.0.0.1:{}", identity.port)])
            .args(["--workspace", "vesta", "--project", "inbox"])
            .env("AI_MEMORY_AUTH_TOKEN", &identity.token)
            .env("AI_MEMORY_EMBEDDING_PROVIDER", "none")
            // O trecho da resposta só chega ao servidor com a captura ligada.
            .env("AI_MEMORY_CAPTURE_ASSISTANT", "true")
            // A consolidação é feita por uma IA escolhida pela pessoa; o servidor não chama nenhuma sozinho.
            .env("AI_MEMORY_AUTO_IMPROVE__SCHEDULER__ENABLED", "false")
            // O perfil só aprende sozinho o que apareceu em dois projetos ou mais.
            .env("AI_MEMORY_PROFILE__MIN_PROJECTS", "2")
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("Não deu para iniciar o AI Memory ({})", self.exe.display()))?;
        let pid_file = self.dir.join("vesta-server.pid");
        if let Some(pid) = child.id() {
            std::fs::write(pid_file, pid.to_string())?;
        }
        let job = Job::tied(&child).ok();
        let log = Arc::new(Mutex::new(String::new()));
        collect(child.stdout.take(), log.clone());
        collect(child.stderr.take(), log.clone());
        let health = format!("{}/healthz", identity.url());
        for _ in 0..100 {
            if child.try_wait()?.is_some() || self.stopped.load(Ordering::Relaxed) {
                break;
            }
            let probe = http.get(&health).timeout(Duration::from_secs(1)).send().await;
            if probe.is_ok_and(|r| r.status().is_success()) {
                return Ok(Running { child: Some(child), _job: job, endpoint: endpoint(identity) });
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        let _ = child.kill().await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        bail!("{}", lock::explain(&log.lock().unwrap_or_else(|p| p.into_inner())))
    }

    /// A conexão caiu: um servidor adotado pode ter sumido, então o próximo uso procura de novo.
    pub async fn forget_adopted(&self) {
        let mut state = self.state.lock().await;
        if state.running.as_ref().is_some_and(|r| r.child.is_none()) && !cfg!(test) {
            state.running = None;
        }
    }

    /// O endereço, sem iniciar nada.
    pub async fn current(&self) -> Option<Endpoint> {
        self.state.lock().await.running.as_ref().map(|r| r.endpoint.clone())
    }

    #[cfg(test)]
    pub async fn pid(&self) -> Option<u32> {
        self.state.lock().await.running.as_ref()?.child.as_ref()?.id()
    }

    /// Encerra o que esta execução iniciou e não deixa iniciar de novo.
    pub async fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        let mut state = self.state.lock().await;
        if let Some(mut child) = state.running.take().and_then(|r| r.child) {
            let _ = child.kill().await;
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
}
