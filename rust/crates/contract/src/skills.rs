//! Contrato das skills: a biblioteca, a importação com rascunho para revisão e o que vai para um chat.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    Extra,
    ai::Provider,
    chat::Activity,
    refine::{ProposalMeta, SkillProposalFiles, Trial},
    request,
};

/// Quantas skills um "/nome" chama por mensagem.
pub const MAX_MENTIONS: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillMode {
    /// A IA decide quando carregar (entra no catálogo).
    #[default]
    Auto,
    /// Só quando a pessoa digita "/nome".
    Slash,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    /// `paste`, `file`, `native`, `github` ou `vesta`.
    pub kind: String,
    pub label: String,
    pub url: String,
    pub path: String,
    pub license: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Recent {
    pub chat_id: String,
    pub at: i64,
}

/// O `skill.json` de uma skill da biblioteca.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SkillMeta {
    pub name: String,
    pub description: String,
    pub source: Source,
    pub enabled: bool,
    pub mode: SkillMode,
    /// Por IA: `ok` ou o motivo de não funcionar nela.
    pub compat: BTreeMap<String, String>,
    pub adapted_by: Option<String>,
    pub changes: Vec<String>,
    pub tokens: u64,
    pub created_at: i64,
    pub updated_at: i64,
    pub uses: u64,
    pub last_used_at: i64,
    pub recent: Vec<Recent>,
    pub reviewed_at: i64,
    /// Versões anteriores do SKILL.md (`versions/<n>.md`), a mais nova primeiro.
    pub versions: Vec<serde_json::Value>,
    /// Proposta de refino esperando a pessoa.
    pub proposal: Option<serde_json::Value>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Risk,
    Warn,
    Tip,
}

/// Um achado da verificação de saúde. O valor de um segredo nunca aparece aqui.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub id: String,
    pub level: Level,
    pub text: String,
    #[serde(rename = "where", default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SupportFile {
    pub path: String,
    pub size: u64,
    pub script: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SkillDetail {
    pub meta: SkillMeta,
    pub text: String,
    pub original: Option<String>,
    pub files: Vec<SupportFile>,
}

#[derive(Clone, Debug)]
pub enum ScanInput {
    /// Texto colado.
    Paste(String),
    /// Um SKILL.md, um .md ou uma pasta que a pessoa escolheu.
    Path(String),
    Github(String),
    /// Uma pasta que [`NativeSkills`] listou (skill de outra IA).
    Native(String),
}

#[derive(Clone, Debug)]
pub struct ScanCandidate {
    pub key: usize,
    pub name: String,
    pub description: String,
    pub files: usize,
    pub skipped: Vec<String>,
    pub has_scripts: bool,
    pub license: String,
    pub exists: bool,
    pub tokens: u64,
    pub health: Vec<Finding>,
}

#[derive(Clone, Debug)]
pub struct Scan {
    pub id: String,
    pub label: String,
    pub truncated: bool,
    pub candidates: Vec<ScanCandidate>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DraftStatus {
    #[default]
    Waiting,
    Running,
    Ready,
    Error,
}

/// Uma skill importada esperando a pessoa salvar ou descartar.
#[derive(Clone, Debug, Default)]
pub struct Draft {
    pub id: String,
    pub name: String,
    pub status: DraftStatus,
    pub mode: SkillMode,
    pub provider: Option<Provider>,
    pub error: String,
    pub changes: Vec<String>,
    pub compat: BTreeMap<String, String>,
    pub tokens: u64,
    pub original_tokens: u64,
    pub source: Source,
    pub exists: bool,
    pub has_scripts: bool,
    pub health: Vec<Finding>,
}

#[derive(Clone, Debug, Default)]
pub struct DraftDetail {
    pub draft: Draft,
    pub text: String,
    pub original: String,
    pub files: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SkillsOverview {
    pub skills: Vec<SkillMeta>,
    pub drafts: Vec<Draft>,
}

/// Uma skill que uma IA já tem (só leitura).
#[derive(Clone, Debug, Default)]
pub struct NativeSkill {
    pub provider: Provider,
    pub name: String,
    pub description: String,
    pub label: String,
    pub dir: String,
    pub in_vesta: bool,
}

/// Resultado de [`FindSkill`] (ferramenta `vesta_skill_find`).
#[derive(Clone, Debug, Default, Serialize)]
pub struct FoundSkill {
    pub origem: String,
    pub ai: String,
    pub name: String,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub files: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// A mensagem depois dos "/nome": `text` é o que vai para a IA; sem menção ele volta igual e `skills` vem vazio.
#[derive(Clone, Debug, Default)]
pub struct Expanded {
    pub text: String,
    pub skills: Vec<String>,
    pub notes: Vec<Activity>,
}

#[derive(Clone, Debug, Default)]
pub struct SkillBrief {
    /// Há alguma skill ligada (vale oferecer as ferramentas de skills).
    pub enabled: bool,
    /// O catálogo para o preâmbulo; vazio quando não há o que listar.
    pub preamble: String,
}

pub struct Skills;
pub struct ReadSkill(pub String);
pub struct ReadSkillFile {
    pub name: String,
    pub path: String,
}
/// Só os campos preenchidos mudam.
#[derive(Default)]
pub struct UpdateSkill {
    pub name: String,
    pub enabled: Option<bool>,
    pub mode: Option<SkillMode>,
    pub text: Option<String>,
}
pub struct DeleteSkill(pub String);
pub struct NativeSkills;
pub struct FindSkill {
    pub query: String,
    /// `vesta`, `claude`, `codex` ou vazio (todos).
    pub ai: String,
}
pub struct SkillHealth(pub String);
pub struct ScanSkills(pub ScanInput);
/// Cria rascunhos com o texto como veio. Responde os ids.
pub struct KeepSkills {
    pub scan: String,
    pub keys: Vec<usize>,
}
/// Cria rascunhos que uma IA adapta em segundo plano. Responde os ids.
pub struct AdaptSkills {
    pub scan: String,
    pub keys: Vec<usize>,
    pub provider: Provider,
    pub model: String,
    /// `keep` mantém o idioma original; qualquer outra coisa é português.
    pub lang: String,
}
pub struct RedoDraft {
    pub id: String,
    pub provider: Provider,
    pub model: String,
}
pub struct ReadDraft(pub String);
#[derive(Default)]
pub struct UpdateDraft {
    pub id: String,
    pub name: Option<String>,
    pub text: Option<String>,
    pub mode: Option<SkillMode>,
}
/// Instala os rascunhos prontos. Responde os nomes salvos.
pub struct SaveDrafts {
    pub ids: Vec<String>,
    pub replace: bool,
}
pub struct DiscardDrafts(pub Vec<String>);
pub struct ExpandSkills {
    pub chat: String,
    pub text: String,
}
pub struct SkillsFor {
    pub chat: String,
}

/// Refino: a proposta que espera, com os textos para comparar.
pub struct ReadSkillProposal(pub String);
/// Confere o SKILL.md proposto (recusa riscos) e o guarda sem mudar o que está em uso. Responde os avisos.
pub struct ProposeSkill {
    pub name: String,
    pub text: String,
    pub meta: ProposalMeta,
}
/// Grava o teste na proposta feita em `at`; se ela já foi trocada, não faz nada.
pub struct SetSkillTrial {
    pub name: String,
    pub at: i64,
    pub trial: Trial,
}
pub struct ApplySkillProposal(pub String);
pub struct DiscardSkillProposal(pub String);
pub struct ReadSkillVersion {
    pub name: String,
    pub n: u64,
}
pub struct RestoreSkillVersion {
    pub name: String,
    pub n: u64,
}
/// Os sinais passam a contar de agora.
pub struct MarkSkillReviewed(pub String);

request! {
    ReadSkillProposal => Option<SkillProposalFiles>;
    ProposeSkill => Vec<String>;
    SetSkillTrial => ();
    ApplySkillProposal => ();
    DiscardSkillProposal => ();
    ReadSkillVersion => String;
    RestoreSkillVersion => ();
    MarkSkillReviewed => ();
}

request! {
    Skills => SkillsOverview;
    ReadSkill => SkillDetail;
    ReadSkillFile => String;
    UpdateSkill => SkillMeta;
    DeleteSkill => ();
    NativeSkills => Vec<NativeSkill>;
    FindSkill => Vec<FoundSkill>;
    SkillHealth => Vec<Finding>;
    ScanSkills => Scan;
    KeepSkills => Vec<String>;
    AdaptSkills => Vec<String>;
    RedoDraft => ();
    ReadDraft => DraftDetail;
    UpdateDraft => Draft;
    SaveDrafts => Vec<String>;
    DiscardDrafts => ();
    ExpandSkills => Expanded;
    SkillsFor => SkillBrief;
}

fn name_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    if !bytes.first().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) {
        return 0;
    }
    bytes.iter().take_while(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || **b == b'-').count()
}

/// Os "/nome" de uma mensagem, em ordem e sem repetir. A menção começa a mensagem ou vem depois de um espaço e
/// termina em espaço, pontuação ou no fim: `src/app` e `https://x/y` não contam.
pub fn mentions(text: &str, is_skill: impl Fn(&str) -> bool) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for (at, _) in text.match_indices('/') {
        if found.len() >= MAX_MENTIONS {
            break;
        }
        if text[..at].chars().next_back().is_some_and(|c| !c.is_whitespace()) {
            continue;
        }
        let rest = &text[at + 1..];
        let len = name_len(rest);
        let ends = rest[len..].chars().next().is_none_or(|c| c.is_whitespace() || ".,;:!?)".contains(c));
        let name = &rest[..len];
        if len > 0 && len <= 64 && ends && !found.iter().any(|f| f == name) && is_skill(name) {
            found.push(name.to_owned());
        }
    }
    found
}

/// O "/letras" sendo digitado no cursor (em bytes): onde começa e o que já foi escrito.
pub fn slash_at(text: &str, caret: usize) -> Option<(usize, String)> {
    let before = text.get(..caret)?;
    if text[caret..].chars().next().is_some_and(|c| !c.is_whitespace()) {
        return None;
    }
    let start = before.rfind('/')?;
    let query = &before[start + 1..];
    let boundary = before[..start].chars().next_back().is_none_or(char::is_whitespace);
    let valid = query.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    (boundary && valid).then(|| (start, query.to_lowercase()))
}

/// Põe "/nome " no lugar do que estava sendo digitado; devolve o texto e o novo cursor.
pub fn complete_slash(text: &str, start: usize, end: usize, name: &str) -> (String, usize) {
    let head = format!("{}/{name} ", &text[..start]);
    let caret = head.len();
    (head + text[end..].trim_start(), caret)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mentions_ignore_paths_links_and_unknown_names() {
        let found =
            mentions("/auto. veja src/auto, https://x.com/auto e /outra /auto (/so)", |n| n != "outra");
        assert_eq!(found, ["auto"]);
        assert_eq!(mentions("a /b c /d", |_| true), ["b", "d"]);
    }

    #[test]
    fn slash_completion_replaces_the_token() {
        let (start, query) = slash_at("faça /rev", 10).unwrap();
        assert_eq!(query, "rev");
        assert_eq!(complete_slash("faça /rev", start, 10, "revisar").0, "faça /revisar ");
        assert!(slash_at("src/rev", 7).is_none());
    }
}
