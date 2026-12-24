//! Quests: um objetivo com etapas que as IAs cumprem, cada etapa num chat próprio.
//!
//! O formato gravado é o mesmo do app antigo (`docs("quests")`), para as quests importadas abrirem como estavam.

use serde::{Deserialize, Serialize};

use crate::{
    Extra,
    ai::{Mode, Provider},
    request,
};

pub const MAX_STEPS: usize = 12;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QuestStatus {
    #[default]
    Draft,
    Running,
    Paused,
    Done,
    Failed,
    Cancelled,
}

impl QuestStatus {
    pub fn name(self) -> &'static str {
        match self {
            Self::Draft => "rascunho",
            Self::Running => "rodando",
            Self::Paused => "pausada",
            Self::Done => "concluída",
            Self::Failed => "falhou",
            Self::Cancelled => "cancelada",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepStatus {
    #[default]
    Pending,
    Running,
    Done,
    Error,
    Skipped,
}

impl StepStatus {
    pub fn name(self) -> &'static str {
        match self {
            Self::Pending => "pendente",
            Self::Running => "rodando",
            Self::Done => "feita",
            Self::Error => "com problema",
            Self::Skipped => "pulada",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepKind {
    #[default]
    Work,
    Review,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PauseReason {
    User,
    Error,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlanStatus {
    Running,
    Done,
    #[default]
    Error,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Planning {
    pub chat_id: String,
    pub provider: Provider,
    pub status: PlanStatus,
    pub error: Option<String>,
    pub started_at: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Step {
    pub id: String,
    pub title: String,
    pub instructions: String,
    pub provider: Provider,
    pub model: String,
    pub mode: Mode,
    pub depends_on: Vec<String>,
    pub kind: StepKind,
    pub status: StepStatus,
    pub chat_id: Option<String>,
    pub result: String,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub attempts: u32,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogEntry {
    pub at: i64,
    pub text: String,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Quest {
    pub id: String,
    pub title: String,
    pub goal: String,
    pub guidelines: String,
    pub project_id: Option<String>,
    pub status: QuestStatus,
    pub max_parallel: u32,
    pub steps: Vec<Step>,
    pub log: Vec<LogEntry>,
    pub summary: String,
    pub pause_reason: Option<PauseReason>,
    pub planning: Option<Planning>,
    /// O chat da própria quest: recebe a ideia e depois acompanha as etapas com a pessoa.
    pub lead_chat_id: Option<String>,
    /// Começar sozinha assim que o plano ficar pronto (pedido feito num chat).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub auto_start: bool,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub total: usize,
    /// Feitas e puladas.
    pub done: usize,
    pub running: usize,
    pub errors: usize,
}

impl Quest {
    pub fn progress(&self) -> Progress {
        let count = |f: fn(StepStatus) -> bool| self.steps.iter().filter(|s| f(s.status)).count();
        Progress {
            total: self.steps.len(),
            done: count(|s| matches!(s, StepStatus::Done | StepStatus::Skipped)),
            running: count(|s| s == StepStatus::Running),
            errors: count(|s| s == StepStatus::Error),
        }
    }

    pub fn step(&self, id: &str) -> Option<&Step> {
        self.steps.iter().find(|s| s.id == id)
    }

    pub fn planning_running(&self) -> bool {
        self.planning.as_ref().is_some_and(|p| p.status == PlanStatus::Running)
    }
}

/// Uma etapa como alguém a pede (tela, chat ou plano): só o que veio preenchido vale.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StepSpec {
    pub id: Option<String>,
    pub title: Option<String>,
    pub instructions: Option<String>,
    pub provider: Option<Provider>,
    pub model: Option<String>,
    pub mode: Option<Mode>,
    pub depends_on: Option<Vec<String>>,
    pub kind: Option<StepKind>,
}

#[derive(Clone, Debug, Default)]
pub struct NewQuest {
    pub title: String,
    pub goal: String,
    pub guidelines: String,
    pub project_id: Option<String>,
    pub max_parallel: Option<u32>,
    pub steps: Vec<StepSpec>,
    /// A IA (e o modelo, vazio = padrão) que planeja as etapas.
    pub planner: Option<(Provider, String)>,
    pub auto_start: bool,
}

/// As quests, da mais nova para a mais antiga.
pub struct Quests;
pub struct GetQuest(pub String);
pub struct CreateQuest(pub NewQuest);
/// Só os campos preenchidos mudam. `steps` troca o plano inteiro, e só antes de iniciar.
#[derive(Default)]
pub struct UpdateQuest {
    pub id: String,
    pub title: Option<String>,
    pub goal: Option<String>,
    pub guidelines: Option<String>,
    pub project_id: Option<Option<String>>,
    pub max_parallel: Option<u32>,
    pub steps: Option<Vec<StepSpec>>,
}
pub struct Replan {
    pub id: String,
    pub provider: Provider,
    pub model: String,
}
pub struct StartQuest(pub String);
pub struct PauseQuest(pub String);
pub struct ResumeQuest(pub String);
pub struct CancelQuest(pub String);
pub struct DeleteQuest(pub String);
pub struct RetryStep {
    pub id: String,
    pub step: String,
}
pub struct SkipStep {
    pub id: String,
    pub step: String,
}
/// `by`: quem pediu, para o diário (vazio quando é a pessoa na tela).
pub struct UpdateStep {
    pub id: String,
    pub step: String,
    pub change: StepSpec,
    pub by: String,
}
pub struct AddStep {
    pub id: String,
    pub spec: StepSpec,
    pub by: String,
}
pub struct RemoveStep {
    pub id: String,
    pub step: String,
    pub by: String,
}
/// Uma linha no diário da quest.
pub struct LogQuest {
    pub id: String,
    pub text: String,
}
/// Abre (criando se preciso) o chat da própria quest; responde o id dele.
pub struct QuestChat(pub String);
/// A situação da quest que este chat conduz, para ir junto de cada mensagem; `None` num chat comum.
pub struct QuestBrief {
    pub chat: String,
}

request! {
    Quests => Vec<Quest>;
    GetQuest => Quest;
    CreateQuest => Quest;
    UpdateQuest => Quest;
    Replan => Quest;
    StartQuest => Quest;
    PauseQuest => Quest;
    ResumeQuest => Quest;
    CancelQuest => Quest;
    DeleteQuest => ();
    RetryStep => Quest;
    SkipStep => Quest;
    UpdateStep => Quest;
    AddStep => Quest;
    RemoveStep => Quest;
    LogQuest => ();
    QuestChat => String;
    QuestBrief => Option<String>;
}
