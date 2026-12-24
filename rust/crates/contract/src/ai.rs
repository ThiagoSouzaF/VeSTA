use serde::{Deserialize, Serialize};

use crate::request;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    Claude,
    Codex,
    OpenCode,
    Drael,
}

impl Provider {
    pub const ALL: [Provider; 4] = [Self::Claude, Self::Codex, Self::OpenCode, Self::Drael];

    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Drael => "drael",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
            Self::Drael => "Drael",
        }
    }
}

/// O que a IA pode fazer num chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Só consulta.
    Read,
    /// Pergunta antes de agir.
    Ask,
    /// Acesso completo.
    #[default]
    Edit,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Self::Read, Self::Ask, Self::Edit];

    pub fn name(self) -> &'static str {
        match self {
            Self::Read => "Consultar",
            Self::Ask => "Perguntar antes",
            Self::Edit => "Acesso completo",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    pub const ALL: [Effort; 5] = [Self::Low, Self::Medium, Self::High, Self::Xhigh, Self::Max];

    pub fn id(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
        }
    }
}

/// Uma IA instalada (ou não) neste computador.
#[derive(Clone, Debug, Default)]
pub struct Connection {
    pub provider: Provider,
    pub exe: Option<String>,
    pub version: String,
    /// `None`: a IA não diz se está conectada.
    pub signed_in: Option<bool>,
    pub models: Vec<String>,
}

/// As IAs encontradas. `refresh` procura de novo; sem ele vale a última busca.
#[derive(Clone, Copy, Debug, Default)]
pub struct Connections {
    pub refresh: bool,
}

/// Abre a IA no terminal dela, para entrar na conta ou usar por lá.
pub struct OpenAiTerminal(pub Provider);

request! {
    OpenAiTerminal => ();
    Connections => Vec<Connection>;
}

/// Um turno avulso, fora da lista de conversas: sem memória nem ferramentas. A resposta é o texto da IA.
/// Atendido pelo serviço de chat.
#[derive(Clone, Debug)]
pub struct AskAi {
    pub provider: Provider,
    /// Vazio: o modelo padrão da IA.
    pub model: String,
    pub prompt: String,
    pub cwd: Option<String>,
    pub mode: Mode,
    /// Depois disso a IA é interrompida.
    pub minutes: u64,
}

impl AskAi {
    /// Uma pergunta que não mexe em nada.
    pub fn reading(provider: Provider, model: impl Into<String>, prompt: impl Into<String>) -> Self {
        let (model, prompt) = (model.into(), prompt.into());
        Self { provider, model, prompt, cwd: None, mode: Mode::Read, minutes: 15 }
    }
}

request! {
    AskAi => String;
}
