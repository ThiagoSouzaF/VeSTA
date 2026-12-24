//! Codex: `codex app-server` em JSON-RPC, com os pedidos de aprovação levados até a pessoa. Não há acompanhamento: o
//! app-server não avisa quando um comando em segundo plano termina, então ele é fechado no fim do turno.

use std::{collections::HashMap, time::Duration};

use anyhow::Result;
use serde_json::{Map, Value, json};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until},
};

use super::{Options, Out, next_order, process::Output, process::Process};
use crate::{
    command::{Launch, Protocol},
    parser::display::{clip, str_of},
    session::{Ask, Order, Signal, Turn},
};

#[derive(Clone, Copy)]
enum Step {
    Initialize,
    RateLimits,
    Resume,
    StartThread,
    StartTurn,
    Interrupt,
}

struct Codex {
    process: Process,
    out: Out,
    turn: Turn,
    /// Parâmetros da conversa (política, sandbox, modelo e pasta).
    params: Value,
    replies: mpsc::UnboundedSender<Value>,
    timeout: Duration,
    seq: u64,
    pending: HashMap<u64, (Step, &'static str, Instant)>,
    /// Arquivos de cada alteração pedida, para o cartão de permissão.
    files: HashMap<String, String>,
    thread: String,
    finished: bool,
    stopped: bool,
    closing: bool,
    kill_at: Option<Instant>,
}

pub(super) fn start(
    turn: Turn,
    launch: Launch,
    options: Options,
    out: Out,
    mut orders: mpsc::UnboundedReceiver<Order>,
) -> Result<()> {
    let process = Process::spawn(&turn, &launch, &[], false)?;
    let Protocol::Codex { thread: mut params } = launch.protocol else {
        unreachable!("o driver é do Codex")
    };
    params["cwd"] = turn.cwd.to_string_lossy().into_owned().into();
    let (replies, mut answers) = mpsc::unbounded_channel();
    let mut codex = Codex {
        process,
        out,
        turn,
        params,
        replies,
        timeout: options.request_timeout,
        seq: 0,
        pending: HashMap::new(),
        files: HashMap::new(),
        thread: String::new(),
        finished: false,
        stopped: false,
        closing: false,
        kill_at: None,
    };
    let client = json!({ "name": "vesta", "title": "VeSTA", "version": env!("CARGO_PKG_VERSION") });
    codex.request(Step::Initialize, "initialize", json!({ "clientInfo": client, "capabilities": null }));
    tokio::spawn(async move {
        let listener = codex.out.tx.clone();
        let code = loop {
            let deadline = codex.pending.values().map(|(_, _, at)| *at).min();
            let kill = codex.kill_at;
            tokio::select! {
                output = codex.process.next() => match output {
                    Output::Line(line) => codex.line(&line),
                    Output::Exit(code) => break code,
                },
                order = next_order(&mut orders) => if matches!(order, Order::Stop | Order::StopFollowing) {
                    codex.stop();
                },
                Some(reply) = answers.recv() => codex.process.send(&reply),
                _ = sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => codex.expire(),
                _ = sleep_until(kill.unwrap_or_else(Instant::now)), if kill.is_some() => {
                    codex.kill_at = None;
                    codex.process.kill_tree();
                }
                _ = listener.closed(), if !codex.stopped => codex.stop(),
            }
        };
        let failure = (!codex.finished).then(|| (code, codex.process.stderr()));
        codex.out.turn_ended(failure, codex.stopped, false);
        codex.out.send(Signal::Exited);
    });
    Ok(())
}

impl Codex {
    fn request(&mut self, step: Step, method: &'static str, params: Value) {
        self.seq += 1;
        self.pending.insert(self.seq, (step, method, Instant::now() + self.timeout));
        let mut message = json!({ "jsonrpc": "2.0", "id": self.seq, "method": method });
        if !params.is_null() {
            message["params"] = params;
        }
        self.process.send(&message);
    }

    /// O app-server continua rodando depois do turno: fecha a entrada e dá um momento para ele sair.
    fn end(&mut self, grace: Duration) {
        self.pending.clear();
        if !self.closing {
            self.closing = true;
            self.process.close_input();
        }
        let at = Instant::now() + grace;
        self.kill_at = Some(self.kill_at.map_or(at, |old| old.min(at)));
    }

    fn stop(&mut self) {
        self.stopped = true;
        if !self.thread.is_empty() && !self.closing {
            let params = json!({ "threadId": self.thread });
            self.request(Step::Interrupt, "turn/interrupt", params);
        }
        self.end(Duration::from_millis(300));
    }

    fn fail(&mut self, message: String) {
        self.out.accept(&json!({ "method": "error", "params": { "error": { "message": message } } }));
        self.end(Duration::from_millis(1500));
    }

    fn expire(&mut self) {
        let now = Instant::now();
        let late: Vec<u64> = self.pending.iter().filter(|(_, p)| p.2 <= now).map(|(id, _)| *id).collect();
        for id in late {
            // Os limites do plano não valem um turno.
            if let Some((step, method, _)) = self.pending.remove(&id)
                && !matches!(step, Step::RateLimits)
            {
                self.fail(format!("O Codex não respondeu a {method} a tempo"));
            }
        }
    }

    fn line(&mut self, line: &str) {
        let Ok(message) = serde_json::from_str::<Value>(line) else { return };
        let method = str_of(&message["method"]);
        if method.is_empty() {
            let step = message["id"].as_u64().and_then(|id| self.pending.remove(&id));
            if let Some((step, _, _)) = step {
                self.response(step, &message);
            }
            return;
        }
        if !message["id"].is_null() {
            return self.server_request(&message);
        }
        let item = &message["params"]["item"];
        if method == "item/started" && item["type"] == "fileChange" {
            self.files.insert(str_of(&item["id"]).into(), changes(&item["changes"]));
        }
        self.out.accept(&message);
        if method == "turn/completed" && message["params"]["threadId"] == self.thread.as_str() {
            self.finished = true;
            self.end(Duration::from_millis(1500));
        }
    }

    fn response(&mut self, step: Step, message: &Value) {
        let result = &message["result"];
        if message["error"].is_object() {
            return match step {
                // Uma conversa que o Codex não tem mais começa de novo em vez de falhar.
                Step::Resume => self.request(Step::StartThread, "thread/start", self.params.clone()),
                Step::RateLimits | Step::Interrupt => {}
                _ => {
                    let why = str_of(&message["error"]["message"]);
                    self.fail(if why.is_empty() { "Erro do Codex" } else { why }.into())
                }
            };
        }
        match step {
            Step::Initialize => {
                self.process.send(&json!({ "jsonrpc": "2.0", "method": "initialized" }));
                // As janelas do plano sem esperar o primeiro turno.
                self.request(Step::RateLimits, "account/rateLimits/read", Value::Null);
                match self.turn.session.clone() {
                    Some(id) => {
                        let mut params = self.params.clone();
                        params["threadId"] = id.into();
                        self.request(Step::Resume, "thread/resume", params);
                    }
                    None => self.request(Step::StartThread, "thread/start", self.params.clone()),
                }
            }
            Step::RateLimits => {
                self.out.accept(&json!({ "method": "account/rateLimits/read", "params": result }))
            }
            Step::Resume | Step::StartThread => {
                self.thread = str_of(&result["thread"]["id"]).into();
                if self.thread.is_empty() {
                    return self.fail("O Codex não abriu a conversa".into());
                }
                self.out.parser.core.main_thread = Some(self.thread.clone());
                let started =
                    json!({ "method": "thread/started", "params": { "thread": { "id": self.thread } } });
                self.out.accept(&started);
                let input = self.turn.prompt.for_codex();
                self.request(
                    Step::StartTurn,
                    "turn/start",
                    json!({ "threadId": self.thread, "input": input }),
                );
            }
            Step::StartTurn | Step::Interrupt => {}
        }
    }

    fn server_request(&mut self, message: &Value) {
        let id = message["id"].clone();
        let method = str_of(&message["method"]).to_string();
        let p = &message["params"];
        let reply = |result: Value| json!({ "jsonrpc": "2.0", "id": id, "result": result });
        let reason = |fallback: &str| match str_of(&p["reason"]) {
            "" => fallback.to_string(),
            reason => reason.into(),
        };
        let mut ask = Ask {
            subagent: self.out.parser.owner_of_thread(str_of(&p["threadId"])).unwrap_or_default(),
            ..Default::default()
        };
        match method.as_str() {
            "item/commandExecution/requestApproval" => {
                (ask.tool, ask.title) = ("command".into(), reason("Executar um comando"));
                ask.command = str_of(&p["command"]).into();
                let cwd = str_of(&p["cwd"]);
                ask.detail = if cwd.is_empty() { String::new() } else { format!("Pasta: {cwd}") };
            }
            "item/fileChange/requestApproval" => {
                (ask.tool, ask.title) = ("edit".into(), reason("Alterar arquivos"));
                let files = self.files.get(str_of(&p["itemId"])).cloned().unwrap_or_default();
                ask.detail = if files.is_empty() { str_of(&p["grantRoot"]).into() } else { files };
            }
            "item/permissions/requestApproval" => {
                (ask.tool, ask.title) = ("permissions".into(), reason("Ampliar as permissões do sandbox"));
                ask.detail = clip(&p["permissions"].to_string(), 1500);
            }
            "mcpServer/elicitation/request" => {
                ask.tool = "mcp".into();
                let title = str_of(&p["message"]);
                ask.title =
                    if title.is_empty() { "Uma ferramenta MCP pede confirmação" } else { title }.into();
                let names = [str_of(&p["serverName"]), str_of(&p["toolName"])];
                ask.detail = names.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            }
            "item/tool/requestUserInput" => return self.process.send(&reply(json!({ "answers": {} }))),
            _ => {
                let error =
                    json!({ "code": -32601, "message": format!("Não suportado pelo VeSTA: {method}") });
                return self.process.send(&json!({ "jsonrpc": "2.0", "id": id, "error": error }));
            }
        }
        let wanted = p["permissions"].as_object().cloned().unwrap_or_default();
        let answer = self.out.ask(ask);
        let replies = self.replies.clone();
        tokio::spawn(async move {
            let allow = answer.await.allow;
            let decision = if allow { "accept" } else { "decline" };
            let result = match method.as_str() {
                "item/permissions/requestApproval" => {
                    let granted: Map<String, Value> =
                        wanted.into_iter().filter(|(_, v)| allow && !v.is_null() && *v != false).collect();
                    json!({ "permissions": granted, "scope": "turn" })
                }
                "mcpServer/elicitation/request" => {
                    json!({ "action": decision, "content": allow.then(|| json!({})), "_meta": null })
                }
                _ => json!({ "decision": decision }),
            };
            // Um processo que já saiu não espera mais a resposta.
            let _ = replies.send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
        });
    }
}

/// Os arquivos de um patch do Codex, dizendo para onde os movidos vão.
fn changes(list: &Value) -> String {
    let text = |c: &Value| {
        let moved =
            [&c["kind"]["move_path"], &c["move_path"]].into_iter().map(str_of).find(|s| !s.is_empty());
        match moved {
            Some(to) => format!("{} (movido para {to})", str_of(&c["path"])),
            None => str_of(&c["path"]).into(),
        }
    };
    list.as_array().into_iter().flatten().map(text).collect::<Vec<_>>().join(", ")
}
