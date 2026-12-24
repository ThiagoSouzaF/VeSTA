//! Equipes: agents com papéis trabalhando num projeto, com um quadro de tarefas e mensagens entre eles. Aqui ficam os
//! tipos, os pedidos e as regras puras que a tela e o serviço compartilham.
//!
//! Os nomes dos campos são os do app antigo: uma equipe importada abre sem conversão, e o que esta versão não conhece
//! (lugares remotos, arte antiga...) volta para o disco como veio.

mod edit;
mod requests;
mod rules;
mod visual;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    Extra,
    ai::{Mode, Provider},
};

pub use edit::{MemberInput, TeamInput, TeamTemplate, slug, templates};
pub use requests::*;
pub use rules::{MemberState, day_of};
pub use visual::{SCENE_PRESETS, ScenePreset, TeamVisual, scene_preset, scene_problems};

/// A pessoa, como remetente ou destinatário.
pub const HUMAN: &str = "voce";
/// O lugar de quem roda neste computador.
pub const HERE: &str = "pc";
pub const MAX_MEMBERS: usize = 6;
pub const MAX_MESSAGES: usize = 300;
pub const MAX_TASKS: usize = 60;
pub const DEFAULT_BUDGET: u64 = 2_000_000;
pub const DEFAULT_TURNS: u32 = 40;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TeamStatus {
    #[default]
    Idle,
    Running,
    Paused,
    Stopped,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Column {
    #[default]
    Todo,
    Doing,
    Review,
    Done,
}

impl Column {
    pub fn label(self) -> &'static str {
        match self {
            Self::Todo => "A fazer",
            Self::Doing => "Fazendo",
            Self::Review => "Revisão",
            Self::Done => "Feito",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageKind {
    Task,
    Ask,
    Answer,
    Review,
    /// Pede o sim da pessoa.
    Human,
    #[default]
    Note,
}

impl MessageKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Task => "tarefa",
            Self::Ask => "pergunta",
            Self::Answer => "resposta",
            Self::Review => "revisão",
            Self::Human => "seu sim",
            Self::Note => "nota",
        }
    }
}

/// Posição de um cartão na mesa, em frações do tamanho dela.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub role: String,
    /// Quem é e como trabalha, como um SOUL.md.
    pub soul: String,
    pub provider: Provider,
    pub model: String,
    pub mode: Mode,
    pub lead: bool,
    /// `pc` ou o id de uma VPS.
    pub place: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    pub busy: bool,
    /// Quando o último turno começou: o que chegou depois ainda não foi lido.
    pub read_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workdir: Option<String>,
    pub tokens: u64,
    pub turns: u32,
    pub last_line: String,
    /// O turno que roda numa VPS.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job: Option<Value>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for Member {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            role: String::new(),
            soul: String::new(),
            provider: Provider::Claude,
            model: String::new(),
            mode: Mode::Edit,
            lead: false,
            place: HERE.into(),
            x: None,
            y: None,
            chat_id: None,
            busy: false,
            read_at: 0,
            branch: None,
            workdir: None,
            tokens: 0,
            turns: 0,
            last_line: String::new(),
            job: None,
            extra: Extra::new(),
        }
    }
}

impl Member {
    pub fn is_remote(&self) -> bool {
        !self.place.is_empty() && self.place != HERE
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub assignee: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<String>,
    pub column: Column,
    pub by: String,
    pub at: i64,
    pub updated_at: i64,
    pub note: String,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TeamMessage {
    pub id: String,
    pub at: i64,
    /// `None` numa nota do próprio VeSTA.
    pub from: Option<String>,
    pub to: Option<String>,
    pub kind: MessageKind,
    pub text: String,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AskKind {
    /// Pede um sim ou não.
    Human,
    #[default]
    Ask,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AskDecision {
    Yes,
    No,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AskStatus {
    #[default]
    Open,
    Answered,
}

/// Uma pergunta de um agent para a pessoa.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Ask {
    pub id: String,
    pub at: i64,
    pub from: String,
    pub text: String,
    pub kind: AskKind,
    pub status: AskStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<AskDecision>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<i64>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Os tokens gastos num dia.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spent {
    pub day: String,
    pub tokens: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Team {
    pub id: String,
    pub name: String,
    pub project_id: String,
    pub goal: String,
    /// O que todo membro precisa saber.
    pub context: String,
    pub members: Vec<Member>,
    pub max_parallel: u32,
    /// Tokens por dia; 0 é sem teto.
    pub budget: u64,
    /// Turnos a cada começo.
    pub max_turns: u32,
    pub memory: bool,
    pub status: TeamStatus,
    pub tasks: Vec<Task>,
    pub messages: Vec<TeamMessage>,
    pub asks: Vec<Ask>,
    pub spent: Spent,
    /// Turnos desde o último começo.
    pub turns: u32,
    pub note: String,
    /// Já avisou que, sem git, todos dividem a pasta.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub shared_noted: bool,
    /// Onde está o cartão da pessoa.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub you: Option<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visual: Option<TeamVisual>,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for Team {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            project_id: String::new(),
            goal: String::new(),
            context: String::new(),
            members: Vec::new(),
            max_parallel: 2,
            budget: DEFAULT_BUDGET,
            max_turns: DEFAULT_TURNS,
            memory: true,
            status: TeamStatus::Idle,
            tasks: Vec::new(),
            messages: Vec::new(),
            asks: Vec::new(),
            spent: Spent::default(),
            turns: 0,
            note: String::new(),
            shared_noted: false,
            you: None,
            visual: None,
            created_at: 0,
            updated_at: 0,
            extra: Extra::new(),
        }
    }
}
