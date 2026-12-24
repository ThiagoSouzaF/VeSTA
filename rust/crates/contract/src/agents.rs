//! Os agents (Agent Mode): um trabalho com nome que uma IA faz sozinha, no horário ou quando a pessoa pede. Aqui ficam
//! os tipos, os pedidos e as regras puras, iguais no app e no executor que roda com o VeSTA fechado.
//!
//! Os nomes dos campos são os do app antigo: os dados importados abrem sem conversão, e o que esta versão não conhece
//! volta para o disco como veio.

mod diary;
mod edit;
mod prompt;
mod refine;
mod review;
mod schedule;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    Extra,
    ai::{Mode, Provider},
    refine::{AgentProposal, Version},
    request,
};

pub use crate::memory::{RunStatus, Schedule, ScheduleKind};
pub use diary::{End, same_lesson};
pub use edit::{AgentInput, LessonAction, normalize_schedule};
pub use prompt::{
    PromptContext, SkillText, build_prompt, check_model, check_prompt, follow_up_prompt, retry_prompt,
};
pub use review::{
    CheckResult, MAX_ATTEMPTS, Outcome, Step, after_check, after_reply, check_of, criteria_of, lessons_of,
    outcome_of, suggestion_of, summary_of,
};
pub use schedule::{describe_schedule, next_run};

/// Quantas lições um agent guarda.
pub const MAX_LESSONS: usize = 40;
/// Quantas execuções o diário de um agent guarda.
pub const MAX_RUNS: usize = 30;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Trigger {
    #[default]
    Schedule,
    Manual,
    CatchUp,
    Retry,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    Ok,
    Partial,
    Failed,
    NeedsYou,
}

/// Uma execução no diário do agent. Cada uma é um chat próprio (`chat_id`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Run {
    pub id: String,
    pub at: i64,
    pub ended_at: Option<i64>,
    pub trigger: Trigger,
    pub status: RunStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    /// Turnos do ciclo de correção; 0 e 1 querem dizer que o primeiro bastou.
    #[serde(skip_serializing_if = "is_zero")]
    pub attempts: u32,
    /// `check` enquanto a outra IA confere.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<CheckResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check_chat_id: Option<String>,
    /// Vazio numa execução que não começou ou que rodou fora do app.
    pub chat_id: Option<String>,
    pub summary: String,
    pub error: String,
    /// A pessoa parou: não se tenta de novo sozinho.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
    /// Onde rodou com o VeSTA fechado.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn is_never(at: &i64) -> bool {
    *at == 0
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LessonStatus {
    #[default]
    Pending,
    Kept,
    /// Fica escondida para o agent não propor de novo.
    Dropped,
}

/// O que o agent aprendeu. Só as `kept` vão para as próximas execuções.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Lesson {
    pub id: String,
    pub text: String,
    pub status: LessonStatus,
    /// `run`, `chat`, `person`, `place`, `fixed`...
    pub from: String,
    pub at: i64,
    pub run_id: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Um pedido melhor que o agent propôs; só troca o pedido com o sim da pessoa.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Suggestion {
    pub text: String,
    pub at: i64,
    pub run_id: Option<String>,
}

/// Critérios que o agent propôs para uma tarefa sem eles.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CriteriaSuggestion {
    pub items: Vec<String>,
    pub at: i64,
    pub run_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub provider: Provider,
    pub model: String,
    pub project_id: Option<String>,
    pub mode: Mode,
    pub memory: bool,
    /// O catálogo "A IA decide" da biblioteca.
    pub skills: bool,
    /// As skills do próprio agent, que vão inteiras em toda execução.
    pub skill_names: Vec<String>,
    pub schedule: Schedule,
    pub enabled: bool,
    /// Um horário perdido com o app fechado roda uma vez quando ele abre.
    pub catch_up: bool,
    /// "Pronto quando": ok só com todos os itens conferidos.
    pub criteria: Vec<String>,
    /// Depois de um ok, outra IA confere os critérios.
    pub check: bool,
    /// Da mais nova para a mais antiga.
    pub runs: Vec<Run>,
    pub lessons: Vec<Lesson>,
    pub suggestion: Option<Suggestion>,
    pub criteria_suggestion: Option<CriteriaSuggestion>,
    /// Refino: o que havia antes de cada troca, a mais nova primeiro.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<Version>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposal: Option<AgentProposal>,
    /// Quando os sinais foram olhados pela última vez.
    #[serde(skip_serializing_if = "is_never")]
    pub reviewed_at: i64,
    pub next_run_at: Option<i64>,
    pub retry_at: Option<i64>,
    pub last_run_at: Option<i64>,
    /// Execuções que terminaram desde a última visita à tela.
    pub unseen: u32,
    pub created_at: i64,
    pub updated_at: i64,
    /// Onde o agent está instalado para rodar com o app fechado; quem está instalado não roda pelo relógio do app.
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub places: Map<String, Value>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for Agent {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            prompt: String::new(),
            provider: Provider::Claude,
            model: String::new(),
            project_id: None,
            mode: Mode::Read,
            memory: true,
            skills: true,
            skill_names: Vec::new(),
            schedule: edit::manual(),
            enabled: true,
            catch_up: true,
            criteria: Vec::new(),
            check: true,
            runs: Vec::new(),
            lessons: Vec::new(),
            suggestion: None,
            criteria_suggestion: None,
            versions: Vec::new(),
            proposal: None,
            reviewed_at: 0,
            next_run_at: None,
            retry_at: None,
            last_run_at: None,
            unseen: 0,
            created_at: 0,
            updated_at: 0,
            places: Map::new(),
            extra: Extra::new(),
        }
    }
}

impl Agent {
    pub fn is_running(&self) -> bool {
        self.runs.iter().any(|r| r.status == RunStatus::Running)
    }

    pub fn installed_somewhere(&self) -> bool {
        !self.places.is_empty()
    }

    pub fn lessons_with(&self, status: LessonStatus) -> impl Iterator<Item = &Lesson> {
        self.lessons.iter().filter(move |l| l.status == status)
    }
}

/// A execução que acabou de começar; o chat é o dela.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Started {
    pub run: String,
    pub chat: String,
}

/// Todos os agents, o mais novo primeiro.
pub struct Agents;
/// Sem `id` cria; com `id` muda o que a pessoa edita.
pub struct SaveAgent {
    pub id: Option<String>,
    pub input: AgentInput,
}
pub struct ToggleAgent {
    pub id: String,
    pub enabled: bool,
}
/// Os chats das execuções voltam para Conversas.
pub struct DeleteAgent(pub String);
/// A pessoa abriu a tela: zera os avisos.
pub struct SeeAgents;
/// Responde quando a execução começa; o andamento chega pelos eventos do chat e por `Event::Changed`.
/// Para parar, use `StopChat` no chat da execução (ou no da conferência).
pub struct RunAgent(pub String);
pub struct EditLesson {
    pub id: String,
    pub action: LessonAction,
}
pub struct AnswerSuggestion {
    pub id: String,
    pub accept: bool,
}
pub struct AnswerCriteria {
    pub id: String,
    pub accept: bool,
}

/// Refino: a proposta espera no agent sem mudar nada.
pub struct ProposeAgent {
    pub id: String,
    pub proposal: AgentProposal,
}
pub struct ApplyAgentProposal(pub String);
pub struct DiscardAgentProposal(pub String);
pub struct RestoreAgentVersion {
    pub id: String,
    pub n: u64,
}
/// Os sinais passam a contar de agora.
pub struct MarkAgentReviewed(pub String);

request! {
    ProposeAgent => ();
    ApplyAgentProposal => ();
    DiscardAgentProposal => ();
    RestoreAgentVersion => ();
    MarkAgentReviewed => ();
}

request! {
    Agents => Vec<Agent>;
    SaveAgent => Agent;
    ToggleAgent => Agent;
    DeleteAgent => ();
    SeeAgents => ();
    RunAgent => Started;
    EditLesson => Agent;
    AnswerSuggestion => Agent;
    AnswerCriteria => Agent;
}
