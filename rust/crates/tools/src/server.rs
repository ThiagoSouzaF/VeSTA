//! O servidor HTTP (MCP "streamable HTTP", sem sessão): só em 127.0.0.1, numa porta livre, um token por chat e por
//! servidor. O token é o escopo: é dele que sai o chat, nunca do que a IA manda.

use std::{
    convert::Infallible,
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex, MutexGuard},
};

use anyhow::{Context, Result};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    Method, Request, Response, StatusCode,
    body::{Bytes, Incoming},
    header::{AUTHORIZATION, CONTENT_TYPE, HOST, ORIGIN},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use serde_json::Value;
use subtle::ConstantTimeEq;
use tokio::{net::TcpListener, sync::OnceCell, task::JoinSet};
use vesta_contract::{chat::GetChat, new_id};
use vesta_hub::Hub;

use crate::{rpc, tool::Kind};

const MAX_BODY: usize = 1_000_000;

struct Grant {
    token: String,
    kind: Kind,
    chat: String,
}

pub struct Server {
    pub hub: Hub,
    grants: Mutex<Vec<Grant>>,
    /// Só sobe quando o primeiro chat precisa.
    running: OnceCell<(SocketAddr, tokio::task::JoinHandle<()>)>,
}

impl Server {
    pub fn new(hub: Hub) -> Self {
        Self { hub, grants: Mutex::default(), running: OnceCell::new() }
    }

    fn grants(&self) -> MutexGuard<'_, Vec<Grant>> {
        self.grants.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Endereço e credencial de um chat num servidor lógico; o token é o mesmo enquanto o app viver.
    pub async fn endpoint(self: &Arc<Self>, kind: Kind, chat: &str) -> Result<(String, String)> {
        let (address, _) = self.running.get_or_try_init(|| self.listen()).await?;
        let url = format!("http://{address}/{}/mcp", kind.path());
        let mut grants = self.grants();
        let known = grants.iter().find(|g| g.kind == kind && g.chat == chat).map(|g| g.token.clone());
        let token = known.unwrap_or_else(|| {
            // Dois UUID v4: aleatórios do sistema.
            let token = format!("{}{}", new_id(), new_id()).replace('-', "");
            grants.push(Grant { token: token.clone(), kind, chat: chat.into() });
            token
        });
        Ok((url, token))
    }

    async fn listen(self: &Arc<Self>) -> Result<(SocketAddr, tokio::task::JoinHandle<()>)> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .context("Não deu para abrir as ferramentas do VeSTA")?;
        let address = listener.local_addr()?;
        let server = self.clone();
        let task = self.hub.spawn(async move {
            // Abortar esta tarefa derruba também as conexões.
            let mut connections = JoinSet::new();
            while let Ok((stream, _)) = listener.accept().await {
                while connections.try_join_next().is_some() {}
                let server = server.clone();
                connections.spawn(async move {
                    let service = service_fn(move |request| {
                        let server = server.clone();
                        async move { Ok::<_, Infallible>(server.handle(request, address.port()).await) }
                    });
                    // Uma conexão que cai é problema só dela.
                    let _ = http1::Builder::new().serve_connection(TokioIo::new(stream), service).await;
                });
            }
        });
        Ok((address, task))
    }

    pub async fn stop(&self) {
        self.grants().clear();
        if let Some((_, task)) = self.running.get() {
            task.abort();
        }
    }

    /// O chat dono do token, se ele vale para este servidor. Compara todos, em tempo constante.
    fn owner(&self, kind: Kind, token: &str) -> Option<String> {
        let mut found = None;
        for grant in self.grants().iter() {
            let same: bool = grant.token.as_bytes().ct_eq(token.as_bytes()).into();
            if same && grant.kind == kind {
                found = Some(grant.chat.clone());
            }
        }
        found
    }

    async fn handle(&self, request: Request<Incoming>, port: u16) -> Response<Full<Bytes>> {
        let header = |name| request.headers().get(name).and_then(|v| v.to_str().ok());
        // Uma página no navegador não alcança o servidor por DNS rebinding: só os nomes locais são atendidos.
        let local = |host: &str| host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}");
        if !header(HOST).is_some_and(local) {
            return empty(StatusCode::FORBIDDEN);
        }
        let origin = request.headers().get(ORIGIN);
        if origin.is_some_and(|o| !o.to_str().is_ok_and(local_origin)) {
            return empty(StatusCode::FORBIDDEN);
        }
        let path = request.uri().path().trim_end_matches('/');
        let Some(kind) = Kind::ALL.into_iter().find(|k| path == format!("/{}/mcp", k.path())) else {
            return empty(StatusCode::NOT_FOUND);
        };
        let token = header(AUTHORIZATION).and_then(|a| a.strip_prefix("Bearer "));
        let Some(id) = token.and_then(|t| self.owner(kind, t.trim())) else {
            return empty(StatusCode::UNAUTHORIZED);
        };
        // Conferido de novo a cada pedido: o chat pode ter sido apagado ou perdido o acesso.
        let chat = match self.hub.ask(GetChat(id)).await {
            Ok(chat) if kind.allows(&self.hub, &chat).await => chat,
            _ => return empty(StatusCode::UNAUTHORIZED),
        };
        if request.method() != Method::POST {
            return empty(StatusCode::METHOD_NOT_ALLOWED);
        }
        let Ok(body) = Limited::new(request.into_body(), MAX_BODY).collect().await else {
            return empty(StatusCode::PAYLOAD_TOO_LARGE);
        };
        let Ok(message) = serde_json::from_slice::<Value>(&body.to_bytes()) else {
            return empty(StatusCode::BAD_REQUEST);
        };
        match rpc::answer(&self.hub, kind, &chat, &message).await {
            Some(reply) => {
                let mut response = Response::new(Full::from(reply.to_string()));
                let json = hyper::header::HeaderValue::from_static("application/json");
                response.headers_mut().insert(CONTENT_TYPE, json);
                response
            }
            // Notificações não têm resposta.
            None => empty(StatusCode::ACCEPTED),
        }
    }
}

fn local_origin(origin: &str) -> bool {
    let Some(rest) = origin.strip_prefix("http://") else { return false };
    let (host, port) = rest.split_once(':').unwrap_or((rest, "80"));
    matches!(host, "127.0.0.1" | "localhost") && port.parse::<u16>().is_ok()
}

fn empty(status: StatusCode) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::default());
    *response.status_mut() = status;
    response
}
