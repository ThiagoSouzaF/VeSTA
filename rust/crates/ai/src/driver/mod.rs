//! Um turno contra a CLI. Cada driver alimenta o parser, leva os pedidos de permissão até a pessoa e obedece o
//! [`Control`](crate::Control). Depois de `Exited` nada mais é enviado.

mod claude;
mod codex;
mod drael;
mod opencode;
mod process;
#[cfg(test)]
mod tests;

use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use vesta_contract::{ai::Provider, now};

use crate::{
    command::{Launch, Protocol, command},
    locate::locate,
    merge::Merger,
    parser::{Event, Parser},
    session::{Answer, Ask, BackgroundTask, Control, Order, Session, Signal, Turn},
};

#[derive(Clone, Copy)]
pub(crate) struct Options {
    /// Quanto o Claude tem para sair sozinho depois de fechada a entrada.
    pub linger: Duration,
    /// Quanto a CLI tem para começar o turno sozinha depois de uma tarefa terminar.
    pub nudge: Duration,
    /// Um app-server que não responde a um pedido está travado.
    pub request_timeout: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            linger: Duration::from_secs(5),
            nudge: Duration::from_secs(20),
            request_timeout: Duration::from_secs(120),
        }
    }
}

pub(crate) fn start(turn: Turn) -> Result<Session> {
    let name = turn.provider.name();
    let exe =
        locate(turn.provider).with_context(|| format!("Instale ou configure {name} na tela Conexões"))?;
    let launch = command(&turn, &exe)?;
    run(turn, launch, Options::default())
}

pub(crate) fn run(turn: Turn, launch: Launch, options: Options) -> Result<Session> {
    tokio::runtime::Handle::try_current().context("A IA precisa do runtime do VeSTA em andamento")?;
    let (signals, receiver) = mpsc::unbounded_channel();
    let (control, orders) = Control::new();
    let out = Out::new(turn.provider, signals, &turn, &launch);
    match launch.protocol {
        Protocol::Claude => claude::start(turn, launch, options, out, orders)?,
        Protocol::Codex { .. } => codex::start(turn, launch, options, out, orders)?,
        Protocol::OpenCode { .. } => opencode::start(turn, launch, out, orders)?,
        Protocol::Drael => drael::start(turn, launch, out, orders)?,
    }
    Ok(Session { signals: receiver, control })
}

/// A próxima ordem; quando ninguém mais segura o `Control`, fica esperando para sempre.
async fn next_order(orders: &mut mpsc::UnboundedReceiver<Order>) -> Order {
    match orders.recv().await {
        Some(order) => order,
        None => std::future::pending().await,
    }
}

/// O lado que fala com o serviço de chat: parser, itens já mesclados e o erro do turno.
struct Out {
    tx: mpsc::UnboundedSender<Signal>,
    parser: Parser,
    merger: Merger,
    session: String,
    tasks: Vec<BackgroundTask>,
    error: Option<String>,
    /// O que nunca pode aparecer numa mensagem de erro.
    secrets: Vec<String>,
}

impl Out {
    fn new(provider: Provider, tx: mpsc::UnboundedSender<Signal>, turn: &Turn, launch: &Launch) -> Self {
        let tokens = turn.servers.iter().map(|s| s.token.clone());
        let keys = launch.env.iter().filter(|(k, _)| k.ends_with("_KEY")).map(|(_, v)| v.clone());
        Self {
            tx,
            parser: Parser::new(provider),
            merger: Merger::default(),
            session: String::new(),
            tasks: Vec::new(),
            error: None,
            secrets: tokens.chain(keys).filter(|s| s.len() >= 8).collect(),
        }
    }

    fn send(&self, signal: Signal) {
        // Sem ninguém ouvindo, o driver percebe por `tx.closed()` e encerra a IA.
        let _ = self.tx.send(signal);
    }

    fn accept(&mut self, value: &Value) {
        for event in self.parser.accept(value) {
            match event {
                Event::Session(id) if id != self.session => {
                    self.session.clone_from(&id);
                    self.send(Signal::Session(id));
                }
                Event::Session(_) => {}
                Event::Text(text) => self.send(Signal::Text(text)),
                Event::Activity(patch) => {
                    let activity = self.merger.activity(patch, now());
                    self.send(Signal::Activity(activity));
                }
                Event::Subagent(patch) => {
                    let subagent = self.merger.subagent(*patch, now());
                    self.send(Signal::Subagent(subagent));
                }
                Event::Cost(tokens) => self.send(Signal::Cost(tokens)),
                Event::RateLimit { windows, plan } => self.send(Signal::RateLimit { windows, plan }),
                Event::Tasks(tasks) if tasks != self.tasks => {
                    self.tasks.clone_from(&tasks);
                    self.send(Signal::Tasks(tasks));
                }
                Event::Tasks(_) => {}
                Event::Error(message) => self.error = Some(message),
            }
        }
    }

    fn ask(&self, ask: Ask) -> impl Future<Output = Answer> + Send + 'static {
        let (reply, answer) = oneshot::channel();
        self.send(Signal::Ask(ask, reply));
        async move {
            let denied = |_| Answer { allow: false, message: "Negado pelo usuário.".into() };
            answer.await.unwrap_or_else(denied)
        }
    }

    fn next_turn(&mut self) {
        self.parser.next_turn();
        self.error = None;
    }

    /// Fecha o turno. `failure`: a CLI saiu com erro, com o que ela escreveu no stderr.
    fn turn_ended(&mut self, failure: Option<(i32, String)>, stopped: bool, following: bool) {
        let failure = failure.map(|(code, stderr)| match stderr.trim() {
            "" => format!("A IA encerrou com código {code}"),
            text => text.into(),
        });
        let error = self.error.take().or(failure).filter(|_| !stopped).map(|mut error| {
            for secret in &self.secrets {
                error = error.replace(secret, "[removido]");
            }
            error.chars().take(4000).collect()
        });
        self.send(Signal::TurnEnded { text: self.parser.core.text.clone(), error, following });
    }
}
