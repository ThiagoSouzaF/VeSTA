//! Um AI Memory falso em HTTP: o bastante para conferir o que o VeSTA manda e como lê as respostas.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use vesta_contract::memory::Endpoint;

#[derive(Debug)]
pub struct Seen {
    pub path: String,
    pub token: String,
    pub session: String,
    pub body: Value,
}

#[derive(Default)]
pub struct Fake {
    pub seen: Mutex<Vec<Seen>>,
    /// Próximas ferramentas respondem 404, como uma sessão expirada.
    pub expire: Mutex<u32>,
}

impl Fake {
    /// Os argumentos das chamadas a uma ferramenta.
    pub fn calls(&self, tool: &str) -> Vec<Value> {
        let seen = self.seen.lock().unwrap();
        let params = seen.iter().filter(|s| s.body["params"]["name"] == tool);
        params.map(|s| s.body["params"]["arguments"].clone()).collect()
    }

    /// Os eventos recebidos em `/hook/batch`, como `(url, corpo)`.
    pub fn events(&self) -> Vec<(String, Value)> {
        let seen = self.seen.lock().unwrap();
        let batches = seen.iter().filter(|s| s.path == "/hook/batch");
        batches
            .flat_map(|s| s.body.as_array().unwrap())
            .map(|i| (i["url"].as_str().unwrap().to_owned(), i["body"].clone()))
            .collect()
    }

    pub async fn serve() -> (Arc<Self>, Endpoint) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let fake = Arc::new(Self::default());
        let server = fake.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(server.clone().answer(stream));
            }
        });
        (fake, Endpoint { url, token: "token-de-teste-123".into() })
    }

    async fn answer(self: Arc<Self>, mut stream: TcpStream) {
        let mut data = Vec::new();
        let mut chunk = [0; 4096];
        let (head, body) = loop {
            let Ok(n @ 1..) = stream.read(&mut chunk).await else { return };
            data.extend_from_slice(&chunk[..n]);
            let text = String::from_utf8_lossy(&data).into_owned();
            let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
            let length = header(head, "content-length").parse().unwrap_or(0);
            if body.len() >= length {
                break (head.to_owned(), body.to_owned());
            }
        };
        let path = head.split_whitespace().nth(1).unwrap_or_default().to_owned();
        let body: Value = serde_json::from_str(&body).unwrap_or_default();
        let (status, kind, reply) = self.reply(&path, &body);
        self.seen.lock().unwrap().push(Seen {
            path,
            token: header(&head, "authorization").replace("Bearer ", ""),
            session: header(&head, "mcp-session-id"),
            body,
        });
        let response = format!(
            "HTTP/1.1 {status}\r\ncontent-type: {kind}\r\nmcp-session-id: s-1\r\ncontent-length: {}\r\n\
             connection: close\r\n\r\n{reply}",
            reply.len()
        );
        let _ = stream.write_all(response.as_bytes()).await;
    }

    fn reply(&self, path: &str, body: &Value) -> (&'static str, &'static str, String) {
        const JSON: &str = "application/json";
        if path == "/hook/batch" {
            let accepted = body.as_array().map_or(0, Vec::len);
            return ("200 OK", JSON, json!({ "accepted": accepted }).to_string());
        }
        if path == "/admin/profile/list" {
            let entry = json!({ "path": "profile/habits/a.md", "category": "habits", "statement": "Respostas curtas" });
            return ("200 OK", JSON, json!({ "entries": [entry] }).to_string());
        }
        let id = &body["id"];
        if id.is_null() {
            return ("202 Accepted", JSON, String::new());
        }
        if body["method"] == "initialize" {
            return ("200 OK", JSON, json!({ "jsonrpc": "2.0", "id": id, "result": {} }).to_string());
        }
        let mut expire = self.expire.lock().unwrap();
        if *expire > 0 {
            *expire -= 1;
            return ("404 Not Found", JSON, String::new());
        }
        let args = &body["params"]["arguments"];
        let text = match body["params"]["name"].as_str().unwrap_or_default() {
            "memory_briefing" => json!({ "scope": { "project": args["project"] } }).to_string(),
            "memory_query" => json!({ "hits": [{ "path": "a.md", "title": "Nota A" }] }).to_string(),
            "quebrada" => json!({ "error": "página recusada" }).to_string(),
            _ => "{}".into(),
        };
        let result = json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": text }] } });
        // As ferramentas respondem como fluxo de eventos, a outra forma que o protocolo permite.
        ("200 OK", "text/event-stream", format!("event: message\ndata: {result}\n\n"))
    }
}

fn header(head: &str, name: &str) -> String {
    let found = head.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name).then(|| value.trim().to_owned())
    });
    found.unwrap_or_default()
}
