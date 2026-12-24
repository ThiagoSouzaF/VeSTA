//! OpenCode: `opencode serve` (HTTP e eventos SSE) só em 127.0.0.1, com senha criada a cada processo.

use std::{
    collections::{HashMap, HashSet},
    net::TcpListener,
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use futures::StreamExt;
use reqwest::{Client, Method, redirect};
use serde_json::{Value, json};
use tokio::{sync::mpsc, time::timeout};

use super::{Out, next_order, process::Output, process::Process};
use crate::{
    command::{Launch, Protocol},
    parser::display::{clip, str_of},
    session::{Ask, Order, Signal, Turn},
};

#[derive(Clone)]
struct Api {
    client: Client,
    base: String,
    password: String,
}

impl Api {
    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        let url = format!("{}{path}", self.base);
        self.client.request(method, url).basic_auth("opencode", Some(&self.password))
    }

    /// Toda chamada responde na hora (o prompt é assíncrono): uma que trava é um servidor travado.
    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value> {
        let mut request = self.request(method, path).timeout(Duration::from_secs(30));
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.context("O OpenCode não respondeu")?;
        let status = response.status();
        let text = response.text().await?;
        if !status.is_success() {
            bail!("OpenCode {}: {}", status.as_u16(), clip(&text, 300));
        }
        Ok(serde_json::from_str(&text).unwrap_or_default())
    }
}

/// A conversa do chat e as dos subagentes dela.
struct Conversation {
    api: Api,
    session: String,
    children: HashMap<String, String>,
    tree: HashSet<String>,
    roles: HashMap<String, String>,
    finished: bool,
}

pub(super) fn start(
    turn: Turn,
    mut launch: Launch,
    out: Out,
    orders: mpsc::UnboundedReceiver<Order>,
) -> Result<()> {
    let Protocol::OpenCode { model, agent } = &launch.protocol else {
        unreachable!("o driver é do OpenCode")
    };
    let mut prompt = json!({ "parts": turn.prompt.for_opencode()?, "agent": agent });
    if let Some(model) = model {
        prompt["model"] = model.clone();
    }
    let port = TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .context("Sem porta local livre")?
        .port();
    launch.args.extend(["--port".into(), port.to_string()]);
    let password = uuid::Uuid::new_v4().simple().to_string();
    let extra = [("OPENCODE_SERVER_PASSWORD".to_string(), password.clone())];
    let process = Process::spawn(&turn, &launch, &extra, true)?;
    let client = Client::builder().no_proxy().redirect(redirect::Policy::none()).build()?;
    let api = Api { client, base: format!("http://127.0.0.1:{port}"), password };
    tokio::spawn(drive(turn, prompt, process, api, out, orders));
    Ok(())
}

async fn drive(
    turn: Turn,
    prompt: Value,
    mut process: Process,
    api: Api,
    mut out: Out,
    mut orders: mpsc::UnboundedReceiver<Order>,
) {
    let mut conversation = Conversation {
        api,
        session: turn.session.clone().unwrap_or_default(),
        children: HashMap::new(),
        tree: HashSet::new(),
        roles: HashMap::new(),
        finished: false,
    };
    let listener = out.tx.clone();
    let stopped = tokio::select! {
        result = conversation.run(&mut process, &mut out, prompt) => {
            if let Err(error) = result {
                out.accept(&json!({ "type": "error", "error": { "message": error.to_string() } }));
            }
            false
        }
        _ = async { while !matches!(next_order(&mut orders).await, Order::Stop | Order::StopFollowing) {} } => true,
        _ = listener.closed() => true,
    };
    if stopped && !conversation.session.is_empty() {
        let path = format!("/session/{}/abort", conversation.session);
        // Já vamos encerrar o servidor: se o pedido de parada falhar, o grupo morre do mesmo jeito.
        let _ = timeout(Duration::from_secs(3), conversation.api.call(Method::POST, &path, None)).await;
    }
    process.kill_tree();
    while !matches!(process.next().await, Output::Exit(_)) {}
    out.turn_ended(None, stopped, false);
    out.send(Signal::Exited);
}

/// Espera o servidor dizer onde está ouvindo.
async fn listening(process: &mut Process) -> Result<()> {
    loop {
        match process.next().await {
            Output::Line(line) if line.contains("listening on http://") => return Ok(()),
            Output::Line(_) => {}
            Output::Exit(_) => {
                let stderr = process.stderr();
                let last =
                    stderr.trim().lines().last().unwrap_or("O OpenCode encerrou ao iniciar").to_string();
                return Err(anyhow!(last));
            }
        }
    }
}

impl Conversation {
    async fn run(&mut self, process: &mut Process, out: &mut Out, prompt: Value) -> Result<()> {
        timeout(Duration::from_secs(90), listening(process))
            .await
            .map_err(|_| anyhow!("O OpenCode não iniciou o servidor a tempo"))??;
        if !self.session.is_empty() {
            let path = format!("/session/{}", self.session);
            if self.api.call(Method::GET, &path, None).await.is_err() {
                self.session.clear();
            }
        }
        if self.session.is_empty() {
            let created = self.api.call(Method::POST, "/session", Some(json!({}))).await?;
            self.session = str_of(&created["id"]).into();
        }
        self.tree.insert(self.session.clone());
        out.accept(&json!({ "type": "session", "sessionID": self.session }));
        let events =
            self.api.request(Method::GET, "/event").header("accept", "text/event-stream").send().await?;
        let mut events = events.error_for_status()?.bytes_stream();
        let path = format!("/session/{}/prompt_async", self.session);
        self.api.call(Method::POST, &path, Some(prompt)).await?;
        let mut buffer = Vec::new();
        let closed = "O OpenCode encerrou a conexão antes de terminar a resposta";
        while !self.finished {
            let chunk = tokio::select! {
                chunk = events.next() => chunk.and_then(Result::ok).context(closed)?,
                output = process.next() => match output {
                    Output::Line(_) => continue,
                    Output::Exit(_) => bail!(closed),
                },
            };
            buffer.extend_from_slice(&chunk);
            while let Some(end) = buffer.windows(2).position(|w| w == b"\n\n") {
                let block: Vec<u8> = buffer.drain(..end + 2).collect();
                let data: String = String::from_utf8_lossy(&block)
                    .lines()
                    .filter_map(|l| l.strip_prefix("data:"))
                    .map(str::trim)
                    .collect();
                if let Ok(event) = serde_json::from_str::<Value>(&data) {
                    self.handle(&event, out);
                }
            }
        }
        Ok(())
    }

    fn handle(&mut self, event: &Value, out: &mut Out) {
        let kind = str_of(&event["type"]);
        let p = &event["properties"];
        let info = &p["info"];
        let own = p["sessionID"] == self.session.as_str();
        match kind {
            "session.created" | "session.updated" if self.tree.contains(str_of(&info["parentID"])) => {
                let id = str_of(&info["id"]).to_string();
                let title = str_of(&info["title"]);
                self.tree.insert(id.clone());
                self.children.insert(id, if title.is_empty() { "subagente" } else { title }.into());
            }
            "message.updated" => {
                self.roles.insert(str_of(&info["id"]).into(), str_of(&info["role"]).into());
            }
            "message.part.updated" if p["part"]["sessionID"] == self.session.as_str() => {
                self.part(&p["part"], out)
            }
            "permission.asked" if self.tree.contains(str_of(&p["sessionID"])) => self.permission(p, out),
            "session.error" if own => {
                out.accept(&json!({ "type": "error", "sessionID": self.session, "error": p["error"] }));
            }
            "session.idle" if own => self.finished = true,
            _ => {}
        }
    }

    /// Os mesmos formatos que o `opencode run --format json` imprime.
    fn part(&mut self, part: &Value, out: &mut Out) {
        let user = self.roles.get(str_of(&part["messageID"])).is_some_and(|r| r == "user");
        let kind = match str_of(&part["type"]) {
            "text" if !part["time"]["end"].is_null() && !user && part["synthetic"] != true => "text",
            "tool" => "tool_use",
            "step-finish" => "step_finish",
            _ => return,
        };
        out.accept(&json!({ "type": kind, "sessionID": self.session, "part": part }));
    }

    fn permission(&mut self, p: &Value, out: &mut Out) {
        let meta = &p["metadata"];
        let tool = str_of(&p["permission"]);
        let session = str_of(&p["sessionID"]);
        let patterns: Vec<&str> = p["patterns"].as_array().into_iter().flatten().map(str_of).collect();
        let mut ask = Ask { tool: tool.into(), ..Default::default() };
        ask.title = match tool {
            "bash" => "Executar um comando".into(),
            "edit" => "Alterar arquivos".into(),
            other => format!("Usar {other}"),
        };
        if tool == "bash" {
            let command = str_of(&meta["command"]);
            ask.command = if command.is_empty() { patterns.join(" ") } else { command.into() };
        } else {
            let file = [&meta["filepath"], &meta["filePath"], &meta["url"]].into_iter().map(str_of);
            ask.detail = match patch_files(meta) {
                Some(files) => files,
                None => {
                    file.into_iter().find(|s| !s.is_empty()).map_or_else(|| patterns.join(", "), Into::into)
                }
            };
        }
        if session != self.session {
            ask.subagent = self.children.get(session).cloned().unwrap_or_else(|| "subagente".into());
        }
        let answer = out.ask(ask);
        let api = self.api.clone();
        let path = format!("/permission/{}/reply", str_of(&p["id"]));
        tokio::spawn(async move {
            let answer = answer.await;
            let reply = if answer.allow {
                json!({ "reply": "once" })
            } else {
                let message =
                    if answer.message.is_empty() { "Negado pelo usuário.".into() } else { answer.message };
                json!({ "reply": "reject", "message": message })
            };
            // O servidor pode já ter encerrado junto com o turno.
            let _ = api.call(Method::POST, &path, Some(reply)).await;
        });
    }
}

/// Os arquivos de um `apply_patch`: o caminho principal só lista as origens, o destino de um mover vem aqui.
fn patch_files(meta: &Value) -> Option<String> {
    let text = |f: &Value| match str_of(&f["movePath"]) {
        "" => str_of(&f["filePath"]).to_string(),
        to => format!("{} (movido para {to})", str_of(&f["filePath"])),
    };
    Some(meta["files"].as_array()?.iter().map(text).collect::<Vec<_>>().join(", "))
}
