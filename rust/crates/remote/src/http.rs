//! As rotas. Sem framework: um punhado delas, todas explícitas.
//!   GET  /...         o app do celular (público: não tem dados)
//!   POST /api/pair    { code, name } -> { token, device }   (código de uso único)
//!   POST /api/call    { method, args }                      (token; só as operações de `allow`)
//!   POST /api/upload  os bytes de um arquivo                (token)
//!   GET  /ws          eventos

use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    Method, Request, Response,
    body::{Body, Bytes, Incoming},
    header,
};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use vesta_contract::now;

use crate::{
    allow, approvals::Verdict, assets, calls, config::Device, net, refusal::Refusal, server::Conn,
    server::Server,
};

const MAX_BODY: usize = 256 * 1024;
const MAX_UPLOAD: usize = 30 * 1024 * 1024;
const BODY_TIME: Duration = Duration::from_secs(15);
const UPLOAD_TIME: Duration = Duration::from_secs(120);
pub const EXPIRED: &str = "Este aparelho expirou por falta de uso. Pareie de novo no desktop.";
const PAIRING_BUSY: &str =
    "Já existe um pareamento aguardando confirmação no desktop. Tente de novo em instantes.";
const TOO_MANY: &str = "Muitas tentativas. Tente de novo mais tarde.";

pub type Reply = Response<Full<Bytes>>;

pub fn reply(status: u16, content_type: &str, body: impl Into<Bytes>) -> Reply {
    let mut response = Response::new(Full::new(body.into()));
    *response.status_mut() = hyper::StatusCode::from_u16(status).expect("código HTTP fixo");
    set(&mut response, "content-type", content_type);
    response
}

pub fn set(response: &mut Reply, name: &'static str, value: &str) {
    if let Ok(value) = header::HeaderValue::from_str(value) {
        response.headers_mut().insert(name, value);
    }
}

fn json_reply(status: u16, body: &Value) -> Reply {
    let mut response = reply(status, "application/json; charset=utf-8", body.to_string());
    set(&mut response, "cache-control", "no-store");
    response
}

pub fn fail(status: u16, message: &str) -> Reply {
    json_reply(status, &json!({ "error": message }))
}

fn wait(seconds: i64, message: &str) -> Reply {
    let mut response = fail(429, message);
    set(&mut response, "retry-after", &seconds.to_string());
    response
}

fn text<'a>(request: &'a Request<Incoming>, name: &str) -> &'a str {
    request.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or_default()
}

pub async fn handle(server: &Arc<Server>, conn: &Conn, mut request: Request<Incoming>) -> Reply {
    let host = text(&request, "host").to_owned();
    let allowed = net::host_allowed(&host);
    let origin = request.headers().get("origin").map(|v| v.to_str().unwrap_or("null"));
    let mut response = if !allowed {
        fail(421, "Host não permitido")
    } else if !net::origin_allowed(origin, &host) {
        fail(403, "Origem não permitida")
    } else {
        route(server, conn, &mut request).await
    };
    secure(&mut response, allowed.then_some(host.as_str()));
    response
}

/// Vão em toda resposta. Sem nenhum cabeçalho de CORS.
fn secure(response: &mut Reply, host: Option<&str>) {
    let sockets = host.map(|h| format!(" ws://{h} wss://{h}")).unwrap_or_default();
    let policy = format!(
        "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; \
         font-src 'self'; connect-src 'self'{sockets}; manifest-src 'self'; worker-src 'self'; object-src 'none'; \
         base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    );
    set(response, "content-security-policy", &policy);
    set(response, "x-content-type-options", "nosniff");
    set(response, "x-frame-options", "DENY");
    set(response, "referrer-policy", "no-referrer");
    set(response, "cross-origin-resource-policy", "same-origin");
    set(response, "cross-origin-opener-policy", "same-origin");
    set(response, "permissions-policy", "camera=(), microphone=(), geolocation=(), payment=()");
}

async fn route(server: &Arc<Server>, conn: &Conn, request: &mut Request<Incoming>) -> Reply {
    let path = request.uri().path().to_owned();
    let ip = net::client_ip(conn.ip, Some(text(request, "x-forwarded-for")));
    if path == "/ws" {
        return upgrade(conn, ip, request);
    }
    let method = request.method().clone();
    if !path.starts_with("/api/") {
        if method != Method::GET && method != Method::HEAD {
            let mut response = fail(405, "Método não suportado");
            set(&mut response, "allow", "GET, HEAD");
            return response;
        }
        let gzip = text(request, "accept-encoding").contains("gzip");
        return assets::serve(&server.web, &path, gzip, method == Method::HEAD).await;
    }
    if path == "/api/health" && method == Method::GET {
        return json_reply(200, &json!({ "ok": true }));
    }
    if method != Method::POST {
        let mut response = fail(405, "Método não suportado");
        set(&mut response, "allow", "POST");
        return response;
    }
    let ip = ip.to_string();
    let type_is = |wanted: &str| {
        text(request, "content-type").split(';').next().is_some_and(|t| t.trim().eq_ignore_ascii_case(wanted))
    };
    let result = match path.as_str() {
        "/api/upload" if !type_is("application/octet-stream") => {
            return fail(415, "Use application/octet-stream");
        }
        "/api/upload" => upload(server, conn, &ip, request).await,
        _ if !type_is("application/json") => return fail(415, "Use application/json"),
        "/api/pair" => pair(server, conn, &ip, request).await,
        "/api/call" => call(server, conn, &ip, request).await,
        _ => return fail(404, "Não encontrado"),
    };
    result.unwrap_or_else(|response| response)
}

impl From<Refusal> for Reply {
    fn from(refusal: Refusal) -> Self {
        fail(refusal.status, &refusal.message)
    }
}

/// O corpo, com teto de tamanho e de tempo.
async fn read(request: &mut Request<Incoming>, limit: usize, time: Duration) -> Result<Bytes, Reply> {
    let too_big = || {
        let mut response = fail(413, "Corpo da requisição grande demais");
        set(&mut response, "connection", "close");
        response
    };
    // O tamanho declarado é recusado antes de ler qualquer coisa.
    if request.body().size_hint().lower() > limit as u64 {
        return Err(too_big());
    }
    match tokio::time::timeout(time, Limited::new(request.body_mut(), limit).collect()).await {
        Ok(Ok(body)) => Ok(body.to_bytes()),
        Ok(Err(_)) => Err(too_big()),
        Err(_) => Err(fail(408, "O envio demorou demais")),
    }
}

async fn read_json(request: &mut Request<Incoming>) -> Result<Value, Reply> {
    let body = read(request, MAX_BODY, BODY_TIME).await?;
    if body.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice(&body).map_err(|_| fail(400, "JSON inválido"))
}

/// O token vem antes dos limites de falha: um aparelho válido nunca é barrado porque outra pessoa, no mesmo endereço,
/// errou demais.
fn authenticate(
    server: &Server,
    conn: &Conn,
    ip: &str,
    request: &Request<Incoming>,
) -> Result<Device, Reply> {
    let authorization = text(request, "authorization");
    let token = authorization
        .split_once(' ')
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map_or("", |(_, token)| token.trim());
    let device = server.core.owner_of(token);
    let expired = device.as_ref().is_some_and(|d| d.expired(now()));
    let Some(device) = device.filter(|_| !expired) else {
        server.limiters.auth.check(ip, now()).map_err(|s| wait(s, TOO_MANY))?;
        server.limiters.auth.hit(ip, now());
        return Err(if expired {
            json_reply(401, &json!({ "error": EXPIRED, "code": "expired" }))
        } else {
            fail(401, "Aparelho não autorizado")
        });
    };
    let busy = "Muitas requisições deste aparelho. Aguarde um instante.";
    server.limiters.device.check(&device.id, now()).map_err(|s| wait(s, busy))?;
    server.limiters.device.hit(&device.id, now());
    conn.slot.authed();
    server.core.touch(&device.id, ip);
    Ok(device)
}

/// Devolve a vaga do pareamento e da conexão, mesmo se o celular desistir no meio.
struct Waiting<'a>(&'a Server, &'a Conn);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.pairing.store(false, Ordering::SeqCst);
        self.1.held.fetch_sub(1, Ordering::SeqCst);
    }
}

async fn pair(
    server: &Server,
    conn: &Conn,
    ip: &str,
    request: &mut Request<Incoming>,
) -> Result<Reply, Reply> {
    server.limiters.pair.check(ip, now()).map_err(|s| wait(s, TOO_MANY))?;
    let body = read_json(request).await?;
    // A vaga é tomada antes de gastar o código: um segundo celular não perde o dele enquanto o primeiro espera.
    if server.pairing.swap(true, Ordering::SeqCst) {
        return Err(fail(429, PAIRING_BUSY));
    }
    conn.held.fetch_add(1, Ordering::SeqCst);
    let _waiting = Waiting(server, conn);
    let code: String = body["code"].as_str().unwrap_or_default().chars().take(100).collect();
    if code.is_empty() || !server.core.redeem(&code) {
        server.limiters.pair.hit(ip, now());
        return Err(fail(401, "Código inválido ou expirado. Gere outro no desktop."));
    }
    server.limiters.pair.reset(ip);
    // O código não basta: a pessoa no computador tem que aprovar este aparelho.
    let name = crate::config::clean_name(body["name"].as_str().unwrap_or_default());
    let message = format!("Autorizar o aparelho '{name}' ({ip}) a controlar o VeSTA?");
    let detail = "Quem for autorizado controla as IAs deste computador: elas podem ler e alterar arquivos e rodar \
                  comandos. Autorize somente se você acabou de gerar o QR code e este é o seu aparelho.";
    match server.core.approvals.ask(message, detail, "Autorizar").await {
        Verdict::Yes => {}
        Verdict::Timeout => {
            return Err(fail(408, "O desktop não respondeu a tempo. Gere outro código e tente de novo."));
        }
        Verdict::No | Verdict::Busy => return Err(fail(403, "O pareamento foi recusado no desktop.")),
    }
    let (device, token) = server.core.add_device(&name, ip)?;
    let device = json!({
        "id": device.id, "name": device.name,
        "createdAt": device.created_at, "lastSeenAt": device.last_seen_at,
    });
    Ok(json_reply(200, &json!({ "token": token, "device": device })))
}

async fn call(
    server: &Server,
    conn: &Conn,
    ip: &str,
    request: &mut Request<Incoming>,
) -> Result<Reply, Reply> {
    let device = authenticate(server, conn, ip, request)?;
    let body = read_json(request).await?;
    let call = allow::parse(body["method"].as_str().unwrap_or_default(), &body["args"])?;
    // Uma pergunta no computador pode demorar mais que o prazo de conexão, mas quem chega aqui já se identificou.
    let result = calls::run(server, calls::Who { device: &device, ip }, call).await?;
    Ok(json_reply(200, &json!({ "result": result })))
}

async fn upload(
    server: &Server,
    conn: &Conn,
    ip: &str,
    request: &mut Request<Incoming>,
) -> Result<Reply, Reply> {
    authenticate(server, conn, ip, request)?;
    let name = assets::percent_decode(text(request, "x-vesta-name")).unwrap_or_default();
    let name: String = name.chars().take(200).collect();
    if name.trim().is_empty() {
        return Err(fail(400, "Informe o nome do arquivo"));
    }
    let data = read(request, MAX_UPLOAD, UPLOAD_TIME).await.map_err(|mut response| {
        if response.status() == 413 {
            response = fail(413, "Arquivo grande demais (máximo 30 MB)");
            set(&mut response, "connection", "close");
        }
        response
    })?;
    let attachment = calls::upload(server, name, data.into()).await?;
    Ok(json_reply(200, &json!({ "result": attachment })))
}

/// Aceita o WebSocket; a conversa continua em `ws` depois que o HTTP entrega a conexão.
fn upgrade(conn: &Conn, ip: std::net::IpAddr, request: &mut Request<Incoming>) -> Reply {
    let key = text(request, "sec-websocket-key");
    if request.method() != Method::GET
        || !text(request, "upgrade").eq_ignore_ascii_case("websocket")
        || text(request, "sec-websocket-version") != "13"
        || key.is_empty()
    {
        return fail(400, "Pedido de WebSocket inválido");
    }
    let accept = derive_accept_key(key.as_bytes());
    let upgrade = hyper::upgrade::on(request);
    *conn.upgrade.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((upgrade, ip));
    let mut response = reply(101, "text/plain", Bytes::new());
    set(&mut response, "connection", "Upgrade");
    set(&mut response, "upgrade", "websocket");
    set(&mut response, "sec-websocket-accept", &accept);
    response
}
