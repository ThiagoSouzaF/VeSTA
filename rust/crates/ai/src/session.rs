//! O que o serviço de chat precisa saber de uma IA, seja ela qual for.

use std::path::PathBuf;

use anyhow::Result;
use tokio::sync::{mpsc, oneshot};
pub use vesta_contract::chat::BackgroundTask;
use vesta_contract::{
    ai::{Effort, Mode, Provider},
    chat::{Activity, Subagent},
    usage::{Tokens, Window},
};

use crate::prompt::Prompt;

/// Um turno a pedir para uma IA.
#[derive(Clone, Debug, Default)]
pub struct Turn {
    pub provider: Provider,
    pub cwd: PathBuf,
    pub prompt: Prompt,
    pub model: String,
    pub agent: String,
    pub mode: Mode,
    pub effort: Option<Effort>,
    /// A sessão nativa a continuar.
    pub session: Option<String>,
    /// Pastas fora do projeto que a IA pode ler sem perguntar (anexos).
    pub read_dirs: Vec<PathBuf>,
    pub servers: Vec<McpServer>,
    pub env: Vec<(String, String)>,
    /// O processo pode ficar vivo depois do turno enquanto houver tarefas em segundo plano.
    pub follow: bool,
}

/// Um servidor MCP que a IA recebe só neste processo. O token viaja pelo ambiente, nunca pela linha de comando.
#[derive(Clone, Debug)]
pub struct McpServer {
    pub name: String,
    pub url: String,
    pub token: String,
    pub token_env: String,
}

/// O que a IA disse ou fez, na ordem em que aconteceu.
#[derive(Debug)]
pub enum Signal {
    Session(String),
    Text(String),
    /// A atividade inteira, já mesclada; o `id` diz se é nova ou uma atualização.
    Activity(Activity),
    Subagent(Subagent),
    Cost(Tokens),
    RateLimit {
        windows: Vec<Window>,
        plan: Option<String>,
    },
    /// Espera a resposta da pessoa. Soltar o canal sem responder nega o pedido.
    Ask(Ask, oneshot::Sender<Answer>),
    /// A lista de tarefas em segundo plano mudou.
    Tasks(Vec<BackgroundTask>),
    /// O turno acabou. `following`: o processo continua vivo esperando as tarefas.
    TurnEnded {
        text: String,
        error: Option<String>,
        following: bool,
    },
    /// A IA começou outro turno sozinha (uma tarefa terminou).
    TurnStarted,
    /// O processo terminou; nada mais chega depois disto.
    Exited,
}

#[derive(Clone, Debug, Default)]
pub struct Ask {
    pub tool: String,
    pub title: String,
    pub command: String,
    pub detail: String,
    pub subagent: String,
}

#[derive(Clone, Debug)]
pub struct Answer {
    pub allow: bool,
    pub message: String,
}

/// Uma IA respondendo. O serviço lê `signals` e manda por `control`.
pub struct Session {
    pub signals: mpsc::UnboundedReceiver<Signal>,
    pub control: Control,
}

#[derive(Clone)]
pub struct Control(mpsc::UnboundedSender<Order>);

/// O que o driver recebe do outro lado de um [`Control`].
#[derive(Debug)]
pub enum Order {
    Stop,
    StopFollowing,
    StopTask(String),
    Say(Prompt),
}

impl McpServer {
    /// O servidor da memória compartilhada.
    pub fn memory(url: String, token: String) -> Self {
        Self { name: crate::mcp::MEMORY_SERVER.into(), url, token, token_env: "VESTA_MEMORY_TOKEN".into() }
    }
}

impl Control {
    pub fn new() -> (Self, mpsc::UnboundedReceiver<Order>) {
        let (sender, orders) = mpsc::unbounded_channel();
        (Self(sender), orders)
    }
    /// Interrompe a IA e tudo o que ela iniciou.
    pub fn stop(&self) {
        self.order(Order::Stop);
    }
    /// Deixa de acompanhar: só a IA fecha, os processos da pessoa continuam.
    pub fn stop_following(&self) {
        self.order(Order::StopFollowing);
    }
    pub fn stop_task(&self, id: impl Into<String>) {
        self.order(Order::StopTask(id.into()));
    }
    /// Outra mensagem para o processo que está acompanhando.
    pub fn say(&self, prompt: impl Into<Prompt>) {
        self.order(Order::Say(prompt.into()));
    }
    fn order(&self, order: Order) {
        // Um processo que já terminou não tem mais o que obedecer.
        let _ = self.0.send(order);
    }
}

/// Abre a IA do turno. Precisa de um runtime do tokio em andamento.
pub fn start(turn: Turn) -> Result<Session> {
    crate::driver::start(turn)
}
