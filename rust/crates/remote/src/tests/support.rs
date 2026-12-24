use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::bail;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    runtime::Handle,
};
use tokio_tungstenite::{WebSocketStream, client_async, tungstenite::Message as Frame};
use vesta_contract::{
    ai::{Connection, Connections, Mode, Provider},
    attachments::{Attachment, AttachmentFolder, StageBytes},
    chat::*,
    now,
    project::{Project, Projects},
    quests::*,
    remote::*,
    settings::{GetSettings, Settings},
    usage::{GetUsage, Usage},
};
use vesta_hub::Hub;
use vesta_store::Store;

use crate::{Cli, Options, Timings, tokens};

/// O que os serviços de mentira têm e o que receberam.
#[derive(Default)]
pub struct World {
    pub chats: Vec<ChatHead>,
    pub messages: Vec<(String, Message)>,
    pub calls: Vec<String>,
    pub quests: Vec<Quest>,
}

pub struct Desk {
    pub hub: Hub,
    pub store: Store,
    pub world: Arc<Mutex<World>>,
    pub port: u16,
    pub files: PathBuf,
    /// Os comandos que chegaram ao Tailscale de mentira.
    pub tailscale: Arc<Mutex<Vec<String>>>,
    _dir: tempfile::TempDir,
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

pub fn head(id: &str, mode: Mode) -> ChatHead {
    ChatHead { id: id.into(), title: format!("Chat {id}"), mode, ..Default::default() }
}

fn services(hub: &Hub, world: &Arc<Mutex<World>>, files: PathBuf) {
    macro_rules! serve {
        ($request:ty, |$w:ident, $r:pat_param| $body:expr) => {{
            let world = world.clone();
            hub.serve(move |$r: $request| {
                let world = world.clone();
                async move {
                    #[allow(unused_mut, unused_variables)]
                    let mut $w = world.lock().unwrap();
                    $body
                }
            });
        }};
    }
    serve!(Chats, |w, _| Ok(w.chats.clone()));
    serve!(GetChat, |w, r| match w.chats.iter().find(|c| c.id == r.0) {
        Some(c) => Ok(c.clone()),
        None => bail!("Chat não encontrado"),
    });
    serve!(Messages, |w, r| {
        let mine = w.messages.iter().filter(|(c, _)| *c == r.chat);
        let mut list: Vec<Arc<Message>> = mine.map(|(_, m)| Arc::new(m.clone())).collect();
        list.drain(..list.len().saturating_sub(r.limit));
        Ok(Page { messages: list, before: None })
    });
    serve!(Running, |w, _| Ok(Vec::new()));
    serve!(SendMessage, |w, r| {
        w.calls.push(format!("send {} {}", r.chat, r.text));
        Ok(())
    });
    serve!(StopChat, |w, r| {
        w.calls.push(format!("stop {}", r.0));
        Ok(())
    });
    serve!(AnswerPermission, |w, r| {
        w.calls.push(format!("answer {} {:?}", r.id, r.decision));
        Ok(())
    });
    serve!(CreateChat, |w, r| {
        w.calls.push(format!("create {:?}", r.mode));
        Ok(head("novo", r.mode))
    });
    serve!(UpdateChat, |w, r| {
        w.calls.push(format!("update {} {:?}", r.chat, r.mode));
        Ok(head(&r.chat, r.mode.unwrap_or_default()))
    });
    serve!(Quests, |w, _| Ok(w.quests.clone()));
    serve!(GetQuest, |w, r| match w.quests.iter().find(|q| q.id == r.0) {
        Some(q) => Ok(q.clone()),
        None => bail!("Quest não encontrada"),
    });
    serve!(CreateQuest, |w, CreateQuest(new)| {
        let modes: Vec<_> = new.steps.iter().map(|s| s.mode).collect();
        w.calls.push(format!("quest {modes:?}"));
        Ok(Quest { id: "nova".into(), ..Default::default() })
    });
    serve!(StartQuest, |w, r| {
        w.calls.push(format!("start {}", r.0));
        Ok(Quest::default())
    });
    serve!(UpdateStep, |w, r| {
        w.calls.push(format!("step {} {:?}", r.step, r.change.mode));
        Ok(w.quests[0].clone())
    });
    serve!(FollowingChats, |w, _| Ok(vec![Following { chat: "c1".into(), ..Default::default() }]));
    serve!(StopTask, |w, r| {
        w.calls.push(format!("stopTask {} {}", r.chat, r.task));
        Ok(())
    });
    serve!(GetSettings, |w, _| Ok(Settings::default()));
    serve!(Projects, |w, _| {
        let project = Project { id: "p1".into(), name: "Loja".into(), ..Default::default() };
        Ok(vec![Project { path: r"C:\segredo\loja".into(), ..project }])
    });
    serve!(Connections, |w, _| {
        let exe = Some(r"C:\segredo\claude.exe".to_owned());
        Ok(vec![Connection { provider: Provider::Claude, exe, ..Default::default() }])
    });
    serve!(GetUsage, |w, _| Ok(Usage::default()));
    serve!(StageBytes, |w, r| {
        w.calls.push(format!("stage {} {}", r.name, r.bytes.len()));
        let path = r"C:\segredo\_staging\x".into();
        Ok(Attachment { id: "0123456789ab".into(), name: r.name, path, ..Default::default() })
    });
    let folder = files.to_string_lossy().into_owned();
    hub.serve(move |_: AttachmentFolder| {
        let folder = folder.clone();
        async move { Ok(folder) }
    });
}

impl Desk {
    /// Montado, mas desligado, como numa instalação nova.
    pub fn off(times: Timings, serve_status: &str, config: Value) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let web = dir.path().join("web");
        let files = dir.path().join("anexos");
        std::fs::create_dir_all(web.join("assets")).unwrap();
        std::fs::create_dir_all(&files).unwrap();
        std::fs::write(web.join("index.html"), "<!doctype html><title>m</title>").unwrap();
        std::fs::write(web.join("assets/a.js"), "x".repeat(4000)).unwrap();
        std::fs::write(dir.path().join("fora.json"), "{}").unwrap();
        // Em memória: o servidor ainda segura o banco quando a pasta é apagada, e o Windows não a deixaria sair.
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let port = free_port();
        let mut saved = json!({ "bind": "localhost", "port": port });
        saved.as_object_mut().unwrap().extend(config.as_object().cloned().unwrap_or_default());
        store.save_record("remote", &saved).unwrap();

        let hub = Hub::new(Handle::current());
        let world = Arc::new(Mutex::new(World::default()));
        services(&hub, &world, files.clone());
        let tailscale = Arc::new(Mutex::new(Vec::new()));
        let (log, serve) = (tailscale.clone(), serve_status.to_owned());
        let cli = Cli::Fake(Arc::new(move |args: &[&str]| {
            log.lock().unwrap().push(args.join(" "));
            Ok(match args {
                ["status", ..] => r#"{"BackendState":"Stopped"}"#.into(),
                _ => serve.clone(),
            })
        }));
        crate::mount_with(&hub, &store, web, Options { tailscale: cli, times }).unwrap();
        Self { hub, store, world, port, files, tailscale, _dir: dir }
    }

    pub async fn on_with(times: Timings) -> Self {
        let desk = Self::off(times, "{}", json!({}));
        desk.enable(true).await;
        desk
    }

    pub async fn on() -> Self {
        Self::on_with(Timings::default()).await
    }

    pub async fn enable(&self, on: bool) -> RemoteStatus {
        let change = ConfigureRemote { enabled: Some(on), ..Default::default() };
        let status = self.hub.ask(change).await.unwrap();
        assert_eq!(status.running, on, "{}", status.error);
        status
    }

    /// Um aparelho já pareado, gravado antes de montar. Devolve o token.
    pub fn saved_device(age_ms: i64) -> (Value, String) {
        let token = tokens::new_token();
        let at = now() - age_ms;
        let device = json!({
            "id": "d1", "name": "Pixel", "tokenHash": tokens::hash(&token), "createdAt": at, "lastSeenAt": at,
        });
        (json!({ "devices": [device] }), token)
    }

    /// Ligado e com um aparelho pareado.
    pub async fn paired(times: Timings) -> (Self, String) {
        let (config, token) = Self::saved_device(0);
        let desk = Self::off(times, "{}", config);
        desk.enable(true).await;
        (desk, token)
    }

    pub fn calls(&self) -> Vec<String> {
        self.world.lock().unwrap().calls.clone()
    }

    pub async fn approval(&self) -> RemoteApproval {
        for _ in 0..300 {
            if let Some(first) = self.hub.ask(RemoteApprovals).await.unwrap().into_iter().next() {
                return first;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("nenhum pedido de aprovação");
    }

    pub async fn answer(&self, allow: bool) -> RemoteApproval {
        let approval = self.approval().await;
        self.hub.ask(AnswerApproval { id: approval.id.clone(), allow }).await.unwrap();
        approval
    }

    pub fn request(&self, method: &str, path: &str) -> Call {
        let head = vec![("Host".to_owned(), format!("127.0.0.1:{}", self.port))];
        Call { port: self.port, line: format!("{method} {path} HTTP/1.1"), head, body: Vec::new() }
    }

    pub fn post(&self, path: &str, body: &Value) -> Call {
        let mut call = self.request("POST", path).header("Content-Type", "application/json");
        call.body = body.to_string().into_bytes();
        call
    }

    pub fn call(&self, token: &str, method: &str, args: Value) -> Call {
        self.post("/api/call", &json!({ "method": method, "args": args })).bearer(token)
    }

    pub fn pair(&self, code: &str) -> Call {
        self.post("/api/pair", &json!({ "code": code, "name": "Pixel" }))
    }

    pub async fn code(&self) -> String {
        self.hub.ask(CreatePairing).await.unwrap().code
    }

    pub async fn socket(&self) -> Socket {
        let stream = TcpStream::connect(("127.0.0.1", self.port)).await.unwrap();
        let url = format!("ws://127.0.0.1:{}/ws", self.port);
        Socket(client_async(url, stream).await.unwrap().0)
    }

    /// Um WebSocket já autenticado.
    pub async fn live(&self, token: &str) -> Socket {
        let mut socket = self.socket().await;
        socket.say(json!({ "t": "auth", "token": token })).await;
        assert_eq!(socket.next().await.unwrap()["t"], "ready");
        socket
    }
}

/// Um cliente HTTP mínimo, para mandar também o que um navegador não mandaria.
pub struct Call {
    port: u16,
    line: String,
    head: Vec<(String, String)>,
    body: Vec<u8>,
}

pub struct Answer {
    pub status: u16,
    pub head: String,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_default()
    }
}

impl Call {
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.head.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
        self.head.push((name.into(), value.into()));
        self
    }

    pub fn bearer(self, token: &str) -> Self {
        self.header("Authorization", &format!("Bearer {token}"))
    }

    pub fn body(mut self, body: Vec<u8>) -> Self {
        self.body = body;
        self
    }

    pub async fn send(self) -> Answer {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).await.unwrap();
        let mut request = format!("{}\r\nConnection: close\r\n", self.line);
        for (name, value) in &self.head {
            request += &format!("{name}: {value}\r\n");
        }
        if !self.head.iter().any(|(n, _)| n == "Content-Length") {
            request += &format!("Content-Length: {}\r\n", self.body.len());
        }
        request += "\r\n";
        stream.write_all(request.as_bytes()).await.unwrap();
        // O servidor pode recusar e fechar antes de ler o corpo todo.
        let _ = stream.write_all(&self.body).await;
        let mut raw = Vec::new();
        let read = tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut raw));
        let _ = read.await.expect("sem resposta");
        let at = raw.windows(4).position(|w| w == b"\r\n\r\n").expect("resposta sem cabeçalhos");
        let head = String::from_utf8_lossy(&raw[..at]).to_lowercase();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        Answer { status, head, body: raw[at + 4..].to_vec() }
    }
}

pub struct Socket(WebSocketStream<TcpStream>);

impl Socket {
    pub async fn say(&mut self, message: Value) {
        self.0.send(Frame::text(message.to_string())).await.unwrap();
    }

    /// O próximo recado; `Err` com o código quando o servidor fecha.
    pub async fn next(&mut self) -> Result<Value, u16> {
        loop {
            let frame = tokio::time::timeout(Duration::from_secs(5), self.0.next()).await;
            match frame.expect("nada chegou pelo WebSocket") {
                Some(Ok(Frame::Text(text))) => return Ok(serde_json::from_str(&text).unwrap()),
                Some(Ok(Frame::Close(frame))) => return Err(frame.map_or(0, |f| f.code.into())),
                Some(Ok(_)) => {}
                Some(Err(_)) | None => return Err(0),
            }
        }
    }

    /// Os eventos até aparecer um do tipo pedido.
    pub async fn events_until(&mut self, kind: &str) -> Vec<Value> {
        let mut seen = Vec::new();
        loop {
            let message = self.next().await.expect("a conexão fechou");
            seen.extend(message["events"].as_array().cloned().unwrap_or_default());
            if seen.iter().any(|e| e["type"] == kind) {
                return seen;
            }
        }
    }
}
