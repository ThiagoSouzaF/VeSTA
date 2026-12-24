//! Contrato dos Skill Systems: skills que só fazem sentido juntas, com um orçamento por chat.

use serde::{Deserialize, Serialize};

use crate::{Extra, ai::Provider, request};

const MAX_MINUTES: u32 = 24 * 60;
const MAX_TOKENS: u64 = 100_000_000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Origin {
    /// `vesta`, `github`, `folder` ou `native`.
    pub kind: String,
    pub label: String,
    pub url: String,
    pub repo: String,
    pub commit: String,
    pub path: String,
    pub license: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemSkill {
    pub name: String,
    pub description: String,
    pub tokens: u64,
    pub files: usize,
}

/// A pessoa confiou exatamente neste conteúdo.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trust {
    pub commit: String,
    pub at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
}

/// O `system.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SystemMeta {
    pub id: String,
    pub name: String,
    pub description: String,
    pub origin: Origin,
    /// A skill que começa o sistema: o chat a recebe inteira.
    pub entry: String,
    pub skills: Vec<SystemSkill>,
    /// Traz scripts ou programas.
    pub tools: bool,
    pub adapter: Option<String>,
    pub trusted: Option<Trust>,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub uses: u64,
    pub last_used_at: i64,
    #[serde(flatten)]
    pub extra: Extra,
}

/// 0 = sem limite.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Budget {
    pub minutes: u32,
    pub tokens: u64,
}

impl Default for Budget {
    fn default() -> Self {
        Self { minutes: 60, tokens: 3_000_000 }
    }
}

impl Budget {
    pub fn normalized(self) -> Self {
        Self { minutes: self.minutes.min(MAX_MINUTES), tokens: self.tokens.min(MAX_TOKENS) }
    }

    pub fn text(&self) -> String {
        let mut parts = Vec::new();
        if self.minutes > 0 {
            parts.push(format!("até {} min", self.minutes));
        }
        if self.tokens > 0 {
            parts.push(format!("{} tokens novos (sem contar cache)", short(self.tokens)));
        }
        if parts.is_empty() {
            return "sem limite definido".into();
        }
        format!("{}; o VeSTA interrompe quando passar", parts.join(" e "))
    }
}

fn short(n: u64) -> String {
    if n >= 1_000_000 {
        let tenths = (n + 50_000) / 100_000;
        let dot = if tenths.is_multiple_of(10) { String::new() } else { format!(".{}", tenths % 10) };
        format!("{}{dot} mi", tenths / 10)
    } else if n >= 1000 {
        format!("{} mil", (n + 500) / 1000)
    } else {
        n.to_string()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BudgetOver {
    Minutes,
    Tokens,
}

impl BudgetOver {
    pub fn message(self) -> &'static str {
        match self {
            Self::Minutes => "O tempo do orçamento do sistema acabou.",
            Self::Tokens => "Os tokens do orçamento do sistema acabaram.",
        }
    }
}

/// O sistema ligado num chat.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatSystem {
    pub id: String,
    pub name: String,
    pub budget: Budget,
    /// O primeiro turno com ele ligado (0: ainda não houve).
    pub started_at: i64,
    pub tokens: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub over: Option<BudgetOver>,
}

impl ChatSystem {
    pub fn over_at(&self, now: i64) -> Option<BudgetOver> {
        let Budget { minutes, tokens } = self.budget;
        if tokens > 0 && self.tokens >= tokens {
            return Some(BudgetOver::Tokens);
        }
        let limit = i64::from(minutes) * 60_000;
        (minutes > 0 && self.started_at > 0 && now - self.started_at >= limit).then_some(BudgetOver::Minutes)
    }

    /// Quanto falta do tempo; `None` sem limite.
    pub fn ms_left(&self, now: i64) -> Option<u64> {
        let started = if self.started_at > 0 { self.started_at } else { now };
        let end = started + i64::from(self.budget.minutes) * 60_000;
        (self.budget.minutes > 0).then(|| (end - now).max(0) as u64)
    }
}

/// A etapa em que a IA está: a última linha "Etapa: ..." da resposta.
pub fn stage_of(text: &str) -> String {
    let stage = text.lines().rev().find_map(|line| {
        let rest = line.trim_start().trim_start_matches('*').strip_prefix("Etapa:")?;
        let name = rest.trim_start_matches('*').trim().trim_end_matches('*');
        (!name.is_empty()).then_some(name)
    });
    stage.unwrap_or_default().chars().take(80).collect()
}

#[derive(Clone, Debug, Default)]
pub struct FoundSystemSkill {
    pub name: String,
    pub description: String,
    pub dir: String,
}

/// Um grupo achado entre as skills que as IAs já têm.
#[derive(Clone, Debug, Default)]
pub struct FoundSystem {
    pub key: String,
    pub name: String,
    pub label: String,
    pub providers: Vec<Provider>,
    pub remote: String,
    pub commit: String,
    /// `plugin`, `git`, `prefixo`, `citações`.
    pub signals: Vec<String>,
    pub entry: String,
    pub skills: Vec<FoundSystemSkill>,
}

#[derive(Clone, Debug)]
pub enum SystemInput {
    Github(String),
    Folder(String),
    /// A `key` de um [`FoundSystem`].
    Found(String),
}

#[derive(Clone, Debug, Default)]
pub struct PreviewSkill {
    pub name: String,
    pub description: String,
    pub files: usize,
    pub skipped: usize,
    pub scripts: bool,
    pub tokens: u64,
}

#[derive(Clone, Debug, Default)]
pub struct SystemPreview {
    pub scan: String,
    pub name: String,
    pub description: String,
    pub entry: String,
    pub origin: Origin,
    pub tools: bool,
    /// O hash do conteúdo lido: é o que a pessoa confia em [`InstallSystem::trust`].
    pub hash: String,
    pub exists: bool,
    pub skills: Vec<PreviewSkill>,
}

#[derive(Clone, Debug, Default)]
pub struct SystemDetail {
    pub meta: SystemMeta,
    pub entry_text: String,
    pub dir: String,
}

/// O que um turno de um chat com sistema ligado precisa.
#[derive(Clone, Debug, Default)]
pub struct SystemContext {
    pub id: String,
    pub name: String,
    /// A pasta do sistema (vai como pasta extra da IA).
    pub dir: String,
    /// Variáveis para o processo da IA (inclui o `PATH` completo quando o VeSTA roda os programas).
    pub env: Vec<(String, String)>,
    /// Enviar uma vez por sessão nativa, e de novo quando o sistema mudar.
    pub preamble: String,
    pub budget: Budget,
    pub ms_left: Option<u64>,
}

pub struct Systems;
pub struct FoundSystems;
pub struct ScanSystem(pub SystemInput);
pub struct InstallSystem {
    pub scan: String,
    pub name: String,
    pub entry: String,
    /// Obrigatório quando o sistema traz scripts: o `hash` da prévia.
    pub trust: Option<String>,
    pub replace: bool,
}
#[derive(Default)]
pub struct UpdateSystem {
    pub id: String,
    pub enabled: Option<bool>,
    pub entry: Option<String>,
}
pub struct ReadSystem(pub String);
pub struct DeleteSystem(pub String);
/// Liga um sistema no chat com um orçamento, ou desliga (`None`). A contagem recomeça.
pub struct UseSystem {
    pub chat: String,
    pub system: Option<(String, Budget)>,
}
/// O que está ligado num chat, para as telas.
pub struct ChatSystemOf {
    pub chat: String,
}
/// Chamado no começo de cada turno: dá erro se o orçamento acabou; senão o relógio começa.
pub struct SystemFor {
    pub chat: String,
}
/// Soma tokens novos (entrada sem cache + saída) e diz se o orçamento acabou.
pub struct SystemSpent {
    pub chat: String,
    pub tokens: u64,
}

request! {
    Systems => Vec<SystemMeta>;
    FoundSystems => Vec<FoundSystem>;
    ScanSystem => SystemPreview;
    InstallSystem => SystemMeta;
    UpdateSystem => SystemMeta;
    ReadSystem => SystemDetail;
    DeleteSystem => ();
    UseSystem => Option<ChatSystem>;
    ChatSystemOf => Option<ChatSystem>;
    SystemFor => Option<SystemContext>;
    SystemSpent => Option<BudgetOver>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_runs_out_by_tokens_or_time_and_zero_means_no_limit() {
        let mut sys = ChatSystem {
            budget: Budget { minutes: 10, tokens: 1000 },
            started_at: 1_000_000,
            ..Default::default()
        };
        assert_eq!(sys.over_at(1_060_000), None);
        assert_eq!(sys.ms_left(1_060_000), Some(540_000));
        assert_eq!(sys.over_at(1_600_000), Some(BudgetOver::Minutes));
        sys.tokens = 1000;
        assert_eq!(sys.over_at(1_000_000), Some(BudgetOver::Tokens));
        sys.budget = Budget { minutes: 0, tokens: 0 };
        assert_eq!(sys.over_at(i64::MAX), None);
        assert_eq!(
            Budget { minutes: 30, tokens: 1_500_000 }.text().split(';').next().unwrap(),
            "até 30 min e 1.5 mi tokens novos (sem contar cache)"
        );
    }

    #[test]
    fn the_stage_is_the_last_stage_line() {
        assert_eq!(stage_of("oi\nEtapa: Planejar\n**Etapa:** Construir o núcleo\nfim"), "Construir o núcleo");
    }
}
