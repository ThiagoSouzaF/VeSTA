//! Um Google de mentira em 127.0.0.1: login com PKCE, tokens, pasta, envio em partes, lista, lixeira e download.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::Url;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use vesta_backup::DriveUrls;

pub const CLIENT_ID: &str = "cli-123.apps.googleusercontent.com";
pub const CLIENT_SECRET: &str = "GOCSPX-segredo-teste";

#[derive(Default)]
pub struct File {
    pub meta: Value,
    pub content: Vec<u8>,
}

#[derive(Default)]
pub struct State {
    pub files: Vec<(String, File)>,
    pub refresh: HashSet<String>,
    pub access: HashSet<String>,
    pub challenge: String,
    /// As próximas N chamadas do Drive respondem 503.
    pub fail_api: u32,
    /// O próximo envio guarda metade e responde 503.
    pub break_upload: bool,
    pub deny: bool,
    next: u32,
}

impl State {
    pub fn file(&mut self, id: &str) -> Option<&mut File> {
        self.files.iter_mut().find(|(i, _)| i == id).map(|(_, f)| f)
    }

    fn add(&mut self, mut meta: Value) -> String {
        self.next += 1;
        let id = format!("f{:012}", self.next);
        meta["id"] = json!(id);
        meta["createdTime"] = json!(format!("2026-11-01T10:{:02}:00Z", self.next));
        self.files.push((id.clone(), File { meta, content: Vec::new() }));
        id
    }
}

type Reply = (u16, Vec<(&'static str, String)>, Vec<u8>);

fn ok(value: Value) -> Reply {
    (200, Vec::new(), value.to_string().into_bytes())
}

fn error(status: u16, value: Value) -> Reply {
    (status, Vec::new(), value.to_string().into_bytes())
}

struct Request {
    method: String,
    url: Url,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn pairs(text: &[u8]) -> HashMap<String, String> {
    let url = Url::parse(&format!("http://x/?{}", String::from_utf8_lossy(text))).unwrap();
    url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect()
}

fn token(state: &mut State, request: &Request) -> Reply {
    let form = pairs(&request.body);
    if form["client_id"] != CLIENT_ID || form["client_secret"] != CLIENT_SECRET {
        return error(401, json!({ "error": "invalid_client" }));
    }
    state.next += 1;
    let access = format!("at-{}", state.next);
    if form["grant_type"] == "authorization_code" {
        let proof = URL_SAFE_NO_PAD.encode(Sha256::digest(form["code_verifier"].as_bytes()));
        if form["code"] != "codigo" || proof != state.challenge {
            return error(400, json!({ "error": "invalid_grant" }));
        }
        state.refresh.insert("rt-permanente".into());
        state.access.insert(access.clone());
        return ok(json!({ "access_token": access, "refresh_token": "rt-permanente", "expires_in": 3600 }));
    }
    if !state.refresh.contains(&form["refresh_token"]) {
        return error(400, json!({ "error": "invalid_grant" }));
    }
    state.access.insert(access.clone());
    ok(json!({ "access_token": access, "expires_in": 3600 }))
}

fn upload(state: &mut State, id: &str, request: &Request) -> Reply {
    let broken = !request.body.is_empty() && std::mem::take(&mut state.break_upload);
    let range = request.headers.get("content-range").cloned().unwrap_or_default();
    let (span, total) = range.trim_start_matches("bytes ").split_once('/').unwrap_or(("", "0"));
    let total: usize = total.parse().unwrap_or(request.body.len());
    let file = state.file(id).expect("sessão de um arquivo criado");
    if let Some((start, _)) = span.split_once('-') {
        file.content.truncate(start.parse().unwrap());
    }
    file.content.extend_from_slice(&request.body);
    if broken {
        file.content.truncate(file.content.len() / 2);
        return error(503, json!({}));
    }
    if file.content.len() < total {
        let have = file.content.len();
        let headers = if have > 0 { vec![("Range", format!("bytes=0-{}", have - 1))] } else { Vec::new() };
        return (308, headers, Vec::new());
    }
    ok(file.meta.clone())
}

fn handle(state: &mut State, request: &Request, base: &str) -> Reply {
    let path = request.url.path().to_owned();
    let query: HashMap<String, String> =
        request.url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    if path == "/token" {
        return token(state, request);
    }
    if path == "/revoke" {
        state.refresh.remove(&pairs(&request.body)["token"]);
        return ok(json!({}));
    }
    if let Some(id) = path.strip_prefix("/session/") {
        return upload(state, id, request);
    }
    let bearer = request.headers.get("authorization").and_then(|v| v.strip_prefix("Bearer "));
    if !bearer.is_some_and(|t| state.access.contains(t)) {
        return error(401, json!({ "error": { "message": "Invalid Credentials" } }));
    }
    if state.fail_api > 0 {
        state.fail_api -= 1;
        return error(503, json!({}));
    }
    match (request.method.as_str(), path.as_str()) {
        (_, "/api/about") => {
            ok(json!({ "user": { "emailAddress": "pessoa@exemplo.com", "displayName": "Pessoa" } }))
        }
        ("POST", "/upload/files") => {
            let id = state.add(serde_json::from_slice(&request.body).unwrap());
            (200, vec![("Location", format!("{base}/session/{id}"))], Vec::new())
        }
        ("POST", "/api/files") => {
            ok(json!({ "id": state.add(serde_json::from_slice(&request.body).unwrap()) }))
        }
        ("GET", "/api/files") => {
            let q = &query["q"];
            let found: Vec<Value> = state
                .files
                .iter()
                .filter(|(_, f)| f.meta["trashed"] != true)
                .filter(|(_, f)| match q.split_once("' in parents") {
                    Some((parent, _)) => f.meta["parents"][0] == parent.trim_start_matches('\''),
                    None => f.meta["appProperties"]["vesta"] == "backups",
                })
                .map(|(_, f)| {
                    let mut meta = f.meta.clone();
                    meta["size"] = json!(f.content.len().to_string());
                    meta
                })
                .collect();
            ok(json!({ "files": found }))
        }
        (method, path) => {
            let Some(file) = path.strip_prefix("/api/files/").and_then(|id| state.file(id)) else {
                return error(404, json!({ "error": { "message": "File not found" } }));
            };
            if method == "PATCH" {
                let change: Value = serde_json::from_slice(&request.body).unwrap();
                file.meta["trashed"] = change["trashed"].clone();
            }
            if query.get("alt").is_some_and(|a| a == "media") {
                return (200, Vec::new(), file.content.clone());
            }
            ok(file.meta.clone())
        }
    }
}

async fn serve(mut stream: TcpStream, state: Arc<Mutex<State>>, base: String) {
    let mut data = Vec::new();
    let mut chunk = [0u8; 65536];
    let end = loop {
        if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        let Ok(n @ 1..) = stream.read(&mut chunk).await else { return };
        data.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&data[..end]).into_owned();
    let mut lines = head.lines();
    let mut first = lines.next().unwrap().split(' ');
    let (method, target) = (first.next().unwrap().to_owned(), first.next().unwrap());
    let url = Url::parse(&format!("{base}{target}")).unwrap();
    let headers: HashMap<String, String> =
        lines.filter_map(|l| l.split_once(": ")).map(|(k, v)| (k.to_lowercase(), v.to_owned())).collect();
    let length: usize = headers.get("content-length").map_or(0, |v| v.parse().unwrap());
    while data.len() < end + length {
        let Ok(n @ 1..) = stream.read(&mut chunk).await else { return };
        data.extend_from_slice(&chunk[..n]);
    }
    let request = Request { method, url, headers, body: data.split_off(end) };
    let (status, extra, body) = handle(&mut state.lock().unwrap(), &request, &base);
    let mut reply = format!("HTTP/1.1 {status} X\r\nConnection: close\r\nContent-Length: {}\r\n", body.len());
    for (name, value) in extra {
        reply += &format!("{name}: {value}\r\n");
    }
    let _ = stream.write_all(format!("{reply}\r\n").as_bytes()).await;
    let _ = stream.write_all(&body).await;
    let _ = stream.shutdown().await;
}

pub async fn start() -> (DriveUrls, Arc<Mutex<State>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let state = Arc::new(Mutex::new(State::default()));
    let (served, root) = (state.clone(), base.clone());
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(serve(stream, served.clone(), root.clone()));
        }
    });
    let at = |path: &str| format!("{base}{path}");
    let urls = DriveUrls {
        auth: at("/auth"),
        token: at("/token"),
        revoke: at("/revoke"),
        api: at("/api"),
        upload: at("/upload"),
    };
    (urls, state)
}
