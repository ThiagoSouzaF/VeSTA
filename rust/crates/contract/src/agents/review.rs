//! Como uma resposta conta: o veredito, a conferência, as linhas marcadas e o próximo passo do ciclo de correção.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use super::{RunStatus, Verdict, edit::normalize_criteria};

/// Turnos que uma execução pode gastar até o veredito ser ok.
pub const MAX_ATTEMPTS: u32 = 3;
const MAX_SUMMARY: usize = 280;
const MAX_PROMPT: usize = 8000;
pub(super) const MAX_LESSON: usize = 240;
const MAX_CRITERION: usize = 200;

fn rule(pattern: &str) -> Regex {
    Regex::new(pattern).expect("padrão fixo e testado")
}

/// Uma linha marcada ("Lição: ..."), também em negrito ou numa lista.
fn tag(name: &str) -> Regex {
    rule(&format!(r"(?im)^\s*(?:[-*]\s*)?(?:\*\*)?{name}:?(?:\*\*)?:?\s*(.+)$"))
}

static CODE: LazyLock<Regex> = LazyLock::new(|| rule(r"```[\s\S]*?```"));
static SUMMARY: LazyLock<Regex> =
    LazyLock::new(|| rule(r"(?i)(?:^|\n)\s*(?:\*\*)?Resumo:?(?:\*\*)?:?\s*(.+)"));
static LESSON: LazyLock<Regex> = LazyLock::new(|| tag("Li[çc][ãa]o"));
static SUGGESTION: LazyLock<Regex> = LazyLock::new(|| tag("Pedido sugerido"));
static VERDICT: LazyLock<Regex> = LazyLock::new(|| tag("Veredito"));
static CRITERION: LazyLock<Regex> = LazyLock::new(|| tag("Crit[ée]rio sugerido"));
static CHECK: LazyLock<Regex> = LazyLock::new(|| tag("Confer[êe]ncia"));

fn no_code(text: &str) -> String {
    CODE.replace_all(text, " ").into_owned()
}

fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn ellipsis(text: String, max: usize) -> String {
    if text.chars().count() <= max {
        return text;
    }
    let cut: String = text.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
}

pub(super) fn plain_line(text: &str, max: usize) -> String {
    ellipsis(squeeze(&text.replace(['*', '_', '`'], "")), max)
}

/// A primeira linha marcada fora de blocos de código.
fn first(rule: &Regex, text: &str) -> Option<String> {
    rule.captures(&no_code(text)).map(|c| c[1].to_owned())
}

/// As últimas palavras do agent numa linha: a "Resumo:", ou o começo da resposta.
pub fn summary_of(text: &str) -> String {
    let src = no_code(text);
    let plain = SUMMARY.captures(&src).map_or(src.clone(), |c| c[1].to_owned());
    let plain = plain.replace(['#', '>', '*', '_', '`', '|', '[', ']'], "");
    ellipsis(squeeze(&plain), MAX_SUMMARY)
}

/// Até duas linhas "Lição: ...".
pub fn lessons_of(text: &str) -> Vec<String> {
    LESSON
        .captures_iter(&no_code(text))
        .map(|c| plain_line(&c[1], MAX_LESSON))
        // Não a própria "Lição: …" das instruções.
        .filter(|t| t.chars().filter(|c| !c.is_whitespace() && *c != '.' && *c != '…').count() > 3)
        .take(2)
        .collect()
}

pub fn suggestion_of(text: &str) -> Option<String> {
    let found = first(&SUGGESTION, text)?;
    let found: String = found.trim().chars().take(MAX_PROMPT).collect();
    (!found.is_empty()).then_some(found)
}

/// Até cinco linhas "Critério sugerido: ...".
pub fn criteria_of(text: &str) -> Vec<String> {
    let lines = CRITERION
        .captures_iter(&no_code(text))
        .map(|c| plain_line(&c[1], MAX_CRITERION))
        .filter(|t| t.chars().count() > 3)
        .collect();
    let mut items = normalize_criteria(lines);
    items.truncate(5);
    items
}

fn verdict_of(text: &str) -> Option<Verdict> {
    let word = first(&VERDICT, text)?.replace(['*', '_', '`'], "").trim().to_lowercase();
    let starts = |options: &[&str]| options.iter().any(|o| word.starts_with(o));
    if starts(&["ok", "aprovad", "tudo certo"]) {
        Some(Verdict::Ok)
    } else if starts(&["parcial"]) {
        Some(Verdict::Partial)
    } else if starts(&["falh", "erro"]) {
        Some(Verdict::Failed)
    } else if starts(&["precisa"]) {
        Some(Verdict::NeedsYou)
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub status: RunStatus,
    pub verdict: Option<Verdict>,
    pub error: String,
}

/// Sem veredito (execuções antigas) a resposta ter chegado basta.
pub fn outcome_of(text: &str) -> Outcome {
    let verdict = verdict_of(text);
    let label = match verdict {
        None | Some(Verdict::Ok) => {
            return Outcome { status: RunStatus::Ok, verdict, error: String::new() };
        }
        Some(Verdict::Partial) => "Parcial",
        Some(Verdict::Failed) => "Falhou",
        Some(Verdict::NeedsYou) => "Precisa de você",
    };
    Outcome { status: RunStatus::Error, verdict, error: format!("{label}: {}", summary_of(text)) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckResult {
    Ok,
    Failed,
    Unsure,
}

/// A conferência termina com "Conferência: ok", "... falhou: ..." ou "... não deu: ...".
pub fn check_of(text: &str) -> (CheckResult, String) {
    let line = first(&CHECK, text).map(|l| plain_line(&l, 400)).unwrap_or_default();
    let note = match line.find([':', '—', '-']) {
        Some(at) => line[at..].trim_start_matches([':', '—', '-']).trim().to_owned(),
        None => line.clone(),
    };
    let lower = line.to_lowercase();
    if lower.starts_with("ok") {
        return (CheckResult::Ok, String::new());
    }
    let result = if lower.starts_with("falh") { CheckResult::Failed } else { CheckResult::Unsure };
    (result, if note.is_empty() { summary_of(text) } else { note })
}

/// O que fazer depois de um turno.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Mais um turno para corrigir; `reason` é o que faltou.
    Retry {
        reason: String,
    },
    /// O veredito foi ok e há critérios: outra IA confere.
    Check,
    Finish(Outcome),
}

/// `check`: há critérios e a conferência está ligada.
pub fn after_reply(text: &str, attempts: u32, check: bool) -> Step {
    let outcome = outcome_of(text);
    let fixable = outcome.status == RunStatus::Error && outcome.verdict != Some(Verdict::NeedsYou);
    if fixable && attempts < MAX_ATTEMPTS {
        Step::Retry { reason: outcome.error }
    } else if outcome.status == RunStatus::Ok && check {
        Step::Check
    } else {
        Step::Finish(outcome)
    }
}

/// Depois da conferência: só uma falha dela muda o ok do agent.
pub fn after_check(result: CheckResult, note: String, attempts: u32) -> Step {
    let ok = Outcome { status: RunStatus::Ok, verdict: Some(Verdict::Ok), error: String::new() };
    match result {
        CheckResult::Failed if attempts < MAX_ATTEMPTS => Step::Retry { reason: note },
        CheckResult::Failed => Step::Finish(Outcome {
            status: RunStatus::Error,
            verdict: Some(Verdict::Partial),
            error: format!("Conferência: {note}"),
        }),
        _ => Step::Finish(ok),
    }
}
