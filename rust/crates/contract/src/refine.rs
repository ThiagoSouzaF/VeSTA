//! Refino de skills e agents: a pessoa conversa com uma IA que propõe uma versão melhor. Nada muda sem o sim dela, e
//! toda troca guarda o que havia antes. Os campos gravados têm os nomes do app antigo.

mod diff;
mod requests;

use serde::{Deserialize, Serialize};

use crate::{
    ai::Provider,
    memory::{RunStatus, Schedule},
};

pub use diff::{DiffLine, DiffOp, diff_hunks, diff_stats, line_diff};
pub use requests::*;

/// Quantas versões anteriores ficam guardadas.
pub const MAX_VERSIONS: usize = 15;
/// Quantas skills ou agents uma revisão automática pode olhar.
pub const PER_RUN: [u32; 4] = [1, 2, 3, 5];

/// Uma linha curta: o motivo de uma versão ou uma mudança de uma proposta.
pub fn clean_note(note: &str) -> String {
    note.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect()
}

/// O que está sendo refinado. É o que o chat de refino guarda em `extra["refine"]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Target {
    Skill { name: String },
    Agent { id: String },
}

impl Target {
    pub fn skill(name: impl Into<String>) -> Self {
        Self::Skill { name: name.into() }
    }

    pub fn agent(id: impl Into<String>) -> Self {
        Self::Agent { id: id.into() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TestCase {
    pub pedido: String,
    pub esperado: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrialStatus {
    #[default]
    Running,
    Done,
    Error,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Winner {
    Proposta,
    Atual,
    #[default]
    Empate,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JudgedCase {
    pub pedido: String,
    pub esperado: String,
    pub winner: Winner,
    pub motivo: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wins {
    pub proposta: u32,
    pub atual: u32,
    pub empate: u32,
}

/// Um pedido em que a descrição (a atual ou a nova) fez a IA escolher errado.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Miss {
    pub pedido: String,
    pub deve: bool,
    pub atual: bool,
    pub proposta: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Triggers {
    pub total: u32,
    /// A proposta não mudou a descrição.
    pub same: bool,
    pub atual: u32,
    pub proposta: u32,
    pub misses: Vec<Miss>,
}

/// O teste de uma proposta de skill: a versão em uso contra a nova, julgadas às cegas.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Trial {
    pub status: TrialStatus,
    pub step: String,
    pub at: i64,
    pub ended_at: Option<i64>,
    pub provider: Provider,
    pub error: String,
    pub cases: Vec<JudgedCase>,
    pub wins: Wins,
    pub triggers: Option<Triggers>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProposalMeta {
    pub at: i64,
    /// `None` quando veio da revisão automática.
    pub chat_id: Option<String>,
    pub provider: Provider,
    /// `chat` ou `auto`.
    pub from: String,
    pub changes: Vec<String>,
    /// O que a verificação da skill estranhou sem chegar a recusar.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    pub tests: Vec<TestCase>,
    pub test: Option<Trial>,
}

/// A proposta guardada num agent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentProposal {
    pub prompt: String,
    /// `Some` troca a lista de lições aprovadas.
    pub lessons: Option<Vec<String>>,
    #[serde(flatten)]
    pub meta: ProposalMeta,
}

/// A proposta de uma skill com os textos para comparar e testar.
#[derive(Clone, Debug, Default)]
pub struct SkillProposalFiles {
    pub meta: ProposalMeta,
    pub text: String,
    pub current: String,
    pub description: String,
    pub current_description: String,
    /// Sem o cabeçalho.
    pub body: String,
    pub current_body: String,
}

/// O que a tela mostra de uma proposta: `current` → `text` (o SKILL.md ou a tarefa do agent).
#[derive(Clone, Debug, Default)]
pub struct Proposal {
    pub meta: ProposalMeta,
    pub text: String,
    pub current: String,
    /// Só de agent: a lista nova, quando a proposta a troca, e a atual.
    pub lessons: Option<Vec<String>>,
    pub current_lessons: Vec<String>,
}

/// O que havia antes de uma troca. `tokens` é de skill; `prompt` e `lessons`, de agent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Version {
    pub n: u64,
    pub at: i64,
    pub note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lessons: Vec<String>,
}

/// Como uma skill ou um agent andou desde a última revisão.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Signals {
    pub since: i64,
    /// Usos da skill ou execuções do agent.
    pub uses: u32,
    pub corrections: u32,
    pub errors: u32,
    /// Lições esperando o sim.
    pub pending: u32,
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub target: Target,
    pub label: String,
    pub weight: u32,
    pub signals: Signals,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReviewItem {
    /// `skill` ou `agent`.
    pub kind: String,
    pub name: String,
    pub proposed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AutoRun {
    pub id: String,
    pub at: i64,
    pub ended_at: Option<i64>,
    /// `manual` ou `schedule`.
    pub trigger: String,
    pub provider: Provider,
    pub status: RunStatus,
    pub reviewed: u32,
    pub proposed: u32,
    pub items: Vec<ReviewItem>,
    pub error: String,
}

/// O refino automático: a IA, a agenda e as últimas revisões.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RefineAuto {
    pub enabled: bool,
    pub provider: Provider,
    pub model: String,
    pub schedule: Schedule,
    pub per_run: u32,
    pub next_run_at: Option<i64>,
    /// Da mais nova para a mais antiga.
    pub runs: Vec<AutoRun>,
}

impl Default for RefineAuto {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: Provider::Claude,
            model: String::new(),
            schedule: Schedule { time: "04:00".into(), ..Default::default() },
            per_run: 3,
            next_run_at: None,
            runs: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct RefineInfo {
    pub alvo: String,
    pub contexto: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Proposed {
    pub guardada: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub avisos: Vec<String>,
    pub proximo: String,
}
