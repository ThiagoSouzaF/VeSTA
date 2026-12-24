//! Claude: stream-json nos dois sentidos. Os pedidos de permissão chegam no stdout e são respondidos no stdin; o
//! processo pode ficar vivo ("acompanhando") enquanto há tarefas em segundo plano.

use anyhow::Result;
use serde_json::{Value, json};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until},
};

use vesta_contract::ai::Provider;

use super::{Options, Out, next_order, process::Output, process::Process};
use crate::{
    command::Launch,
    parser::display::{clip, str_of},
    session::{Ask, Order, Signal, Turn},
};

struct Claude {
    process: Process,
    out: Out,
    options: Options,
    replies: mpsc::UnboundedSender<Value>,
    follow: bool,
    /// Há um turno esperando o `TurnEnded`. Sem ele e com a entrada aberta, está acompanhando.
    pending: bool,
    /// A entrada foi fechada: o processo só precisa sair.
    closing: bool,
    stopped: bool,
    nudge_at: Option<Instant>,
    nudge_text: String,
    kill_at: Option<Instant>,
}

fn user_message(content: impl Into<Value>) -> Value {
    json!({ "type": "user", "message": { "role": "user", "content": content.into() } })
}

fn nudge_text(summary: &str) -> String {
    let done = match summary {
        "" => "Um processo em segundo plano terminou".to_string(),
        summary => format!("O processo em segundo plano terminou ({summary})"),
    };
    format!("{done}. Verifique o resultado e me conte o que aconteceu.")
}

/// O que a ferramenta toca, para o cartão de permissão.
fn detail(input: &Value) -> String {
    let field = |k| str_of(&input[k]);
    let both = || [field("path"), field("pattern")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>();
    let direct =
        [field("file_path"), field("notebook_path"), field("url")].into_iter().find(|s| !s.is_empty());
    match direct {
        Some(text) => text.into(),
        None if !both().is_empty() => both().join(" · "),
        None if !field("description").is_empty() => field("description").into(),
        None if input.as_object().is_some_and(|o| !o.is_empty()) => clip(&input.to_string(), 600),
        None => String::new(),
    }
}

pub(super) fn start(
    turn: Turn,
    launch: Launch,
    options: Options,
    out: Out,
    mut orders: mpsc::UnboundedReceiver<Order>,
) -> Result<()> {
    let message = user_message(turn.prompt.for_claude()?);
    let process = Process::spawn(&turn, &launch, &[], false)?;
    let (replies, mut answers) = mpsc::unbounded_channel();
    let mut claude = Claude {
        process,
        out,
        options,
        replies,
        follow: turn.follow,
        pending: true,
        closing: false,
        stopped: false,
        nudge_at: None,
        nudge_text: String::new(),
        kill_at: None,
    };
    claude.process.send(&message);
    tokio::spawn(async move {
        let listener = claude.out.tx.clone();
        let mut orphaned = false;
        let code = loop {
            let (nudge, kill) = (claude.nudge_at, claude.kill_at);
            tokio::select! {
                output = claude.process.next() => match output {
                    Output::Line(line) => claude.line(&line),
                    Output::Exit(code) => break code,
                },
                order = next_order(&mut orders) => claude.order(order),
                Some(reply) = answers.recv() => claude.process.send(&reply),
                _ = sleep_until(nudge.unwrap_or_else(Instant::now)), if nudge.is_some() => claude.nudge(),
                _ = sleep_until(kill.unwrap_or_else(Instant::now)), if kill.is_some() => {
                    claude.kill_at = None;
                    claude.process.kill_alone();
                }
                _ = listener.closed(), if !orphaned => {
                    orphaned = true;
                    // Acompanhando, só a IA fecha: o que a pessoa deixou rodando continua.
                    let order = if claude.pending { Order::Stop } else { Order::StopFollowing };
                    claude.order(order);
                }
            }
        };
        claude.exited(code);
    });
    Ok(())
}

impl Claude {
    fn idle(&self) -> bool {
        !self.pending && !self.closing
    }

    fn line(&mut self, line: &str) {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            if !line.is_empty() {
                self.process.add_error(line);
            }
            return;
        };
        match str_of(&event["type"]) {
            "control_request" => return self.permission(&event),
            "control_response" | "control_cancel_request" => return,
            _ => {}
        }
        let kind = str_of(&event["type"]);
        let system = if kind == "system" { str_of(&event["subtype"]) } else { "" };
        // A CLI começou um turno sozinha (uma tarefa em segundo plano terminou).
        if self.idle() && (system == "init" || kind == "stream_event" || kind == "assistant") {
            self.begin_turn();
        }
        self.out.accept(&event);
        if self.idle() && system == "task_notification" {
            self.nudge_text = nudge_text(&clip(str_of(&event["summary"]), 160));
            self.nudge_at = Some(Instant::now() + self.options.nudge);
        }
        // O turno vazio de uma tarefa que morreu com o processo anterior não encerra nada: a resposta vem depois.
        let empty = event["num_turns"] == 0 && str_of(&event["result"]).is_empty();
        if kind == "result" && !empty && !self.out.parser.background_running() {
            let tasks = !self.out.parser.core.follow_tasks().is_empty();
            if !self.closing && self.follow && tasks && event["is_error"] != true && self.out.error.is_none()
            {
                if self.pending {
                    self.pending = false;
                    self.out.turn_ended(None, false, true);
                }
            } else {
                self.settle();
            }
        }
    }

    fn begin_turn(&mut self) {
        self.nudge_at = None;
        self.pending = true;
        self.out.next_turn();
        self.out.send(Signal::TurnStarted);
    }

    fn nudge(&mut self) {
        self.nudge_at = None;
        if self.idle() {
            let message = user_message(self.nudge_text.as_str());
            self.begin_turn();
            self.process.send(&message);
        }
    }

    /// Fecha a entrada. O Claude pode continuar vivo só esperando comandos que nunca terminam (um servidor): damos um
    /// momento e encerramos só ele, nunca o que ele deixou rodando.
    fn settle(&mut self) {
        if self.closing {
            return;
        }
        self.closing = true;
        self.nudge_at = None;
        self.process.close_input();
        self.kill_at = Some(Instant::now() + self.options.linger);
    }

    fn order(&mut self, order: Order) {
        match order {
            Order::Stop => {
                self.stopped = true;
                self.settle();
                self.process.kill_tree();
            }
            Order::StopFollowing => self.settle(),
            Order::StopTask(id) if !self.closing => self.process.send(&json!({
                "type": "control_request",
                "request_id": format!("vesta-stop-{id}"),
                "request": { "subtype": "stop_task", "task_id": id },
            })),
            Order::StopTask(_) => {}
            Order::Say(prompt) if !self.closing => {
                self.nudge_at = None;
                if !self.pending {
                    self.pending = true;
                    self.out.next_turn();
                }
                // Um anexo que sumiu não cala a mensagem: o texto dela ainda cita o caminho.
                let content =
                    prompt.for_claude().unwrap_or_else(|_| prompt.text_for(Provider::Claude).into());
                self.process.send(&user_message(content));
            }
            Order::Say(_) => {
                self.pending = true;
                self.out.next_turn();
                self.out.error = Some("O acompanhamento já tinha terminado. Envie de novo.".into());
            }
        }
    }

    fn permission(&mut self, event: &Value) {
        let id = event["request_id"].clone();
        let request = &event["request"];
        if request["subtype"] != "can_use_tool" {
            let error = format!("Não suportado pelo VeSTA: {}", str_of(&request["subtype"]));
            let response = json!({ "subtype": "error", "request_id": id, "error": error });
            return self.process.send(&json!({ "type": "control_response", "response": response }));
        }
        let input = if request["input"].is_object() { request["input"].clone() } else { json!({}) };
        let tool = str_of(&request["tool_name"]);
        let shell = ["bash", "powershell", "shell"].iter().any(|s| tool.eq_ignore_ascii_case(s));
        let title = [&request["description"], &request["display_name"]]
            .into_iter()
            .map(str_of)
            .find(|s| !s.is_empty());
        let blocked = str_of(&request["blocked_path"]);
        let agent = if str_of(&request["agent_id"]).is_empty() { "" } else { "subagente" };
        let answer = self.out.ask(Ask {
            tool: tool.into(),
            title: title.unwrap_or(tool).into(),
            command: if shell { str_of(&input["command"]).into() } else { String::new() },
            detail: match shell {
                false => detail(&input),
                true if blocked.is_empty() => String::new(),
                true => format!("Caminho: {blocked}"),
            },
            subagent: self
                .out
                .parser
                .owner_of(str_of(&request["tool_use_id"]))
                .unwrap_or_else(|| agent.into()),
        });
        let replies = self.replies.clone();
        tokio::spawn(async move {
            let answer = answer.await;
            let decision = if answer.allow {
                json!({ "behavior": "allow", "updatedInput": input })
            } else {
                let message =
                    if answer.message.is_empty() { "Negado pelo usuário.".into() } else { answer.message };
                json!({ "behavior": "deny", "message": message })
            };
            let response = json!({ "subtype": "success", "request_id": id, "response": decision });
            // Um processo que já saiu não espera mais a resposta.
            let _ = replies.send(json!({ "type": "control_response", "response": response }));
        });
    }

    fn exited(&mut self, code: i32) {
        if self.pending {
            // Depois do resultado o código de saída não importa: fomos nós que encerramos.
            let failure = (!self.closing && code != 0).then(|| (code, self.process.stderr()));
            self.out.turn_ended(failure, self.stopped, false);
        }
        self.out.send(Signal::Exited);
    }
}
