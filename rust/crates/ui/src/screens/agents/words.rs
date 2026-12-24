//! Como a situação, os horários e as execuções de um agent aparecem em palavras.

use std::collections::HashSet;

use chrono::{DateTime, Datelike, Local, TimeZone};
use vesta_contract::agents::{Agent, CheckResult, LessonStatus, Run, RunStatus, Trigger, Verdict};

use crate::format::plural;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAYS: [&str; 7] = ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    Running,
    Waiting,
    Ok,
    Error,
    Off,
    New,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "rodando",
            Self::Waiting => "esperando você",
            Self::Ok => "ok",
            Self::Error => "falhou",
            Self::Off => "desligado",
            Self::New => "nunca rodou",
        }
    }

    /// O que pede o olho da pessoa vai em tinta cheia.
    pub fn loud(self) -> bool {
        matches!(self, Self::Running | Self::Waiting | Self::Error)
    }
}

pub fn is_running(run: &Run) -> bool {
    run.status == RunStatus::Running
}

fn waits(run: &Run, waiting: &HashSet<String>) -> bool {
    [&run.chat_id, &run.check_chat_id].into_iter().flatten().any(|c| waiting.contains(c))
}

pub fn status_of(agent: &Agent, waiting: &HashSet<String>) -> Status {
    let last = agent.runs.first();
    if let Some(run) = last.filter(|r| is_running(r)) {
        return if waits(run, waiting) { Status::Waiting } else { Status::Running };
    }
    match last {
        _ if !agent.enabled => Status::Off,
        None => Status::New,
        Some(r) if r.verdict == Some(Verdict::NeedsYou) => Status::Waiting,
        Some(r) if r.status == RunStatus::Ok => Status::Ok,
        Some(_) => Status::Error,
    }
}

/// O que espera o sim da pessoa.
pub fn to_review(agent: &Agent) -> usize {
    agent.lessons_with(LessonStatus::Pending).count()
        + usize::from(agent.suggestion.is_some())
        + usize::from(agent.criteria_suggestion.is_some())
}

/// A linha de números em cima da lista.
pub fn summary(agents: &[Agent], waiting: &HashSet<String>) -> String {
    let count = |s| agents.iter().filter(|a| status_of(a, waiting) == s).count();
    let active = agents.iter().filter(|a| a.enabled).count();
    let mut parts = vec![plural(active, "ligado", "ligados")];
    for (status, text) in
        [(Status::Running, "rodando"), (Status::Waiting, "esperando você"), (Status::Error, "com falha")]
    {
        match count(status) {
            0 => {}
            n => parts.push(format!("{n} {text}")),
        }
    }
    let next = agents
        .iter()
        .filter(|a| a.enabled)
        .filter_map(|a| a.next_run_at.map(|at| (at, a)))
        .min_by_key(|p| p.0);
    if let Some((at, agent)) = next {
        parts.push(format!("próximo: {} {}", agent.name, until(at, vesta_contract::now())));
    }
    parts.join(" · ")
}

fn local(ms: i64) -> DateTime<Local> {
    Local.timestamp_millis_opt(ms).earliest().unwrap_or_default()
}

/// "hoje 08:30", "amanhã 08:30", "sex 09:00", "24/11 09:00".
pub fn when(ms: i64, now: i64) -> String {
    let (at, today) = (local(ms), local(now).date_naive());
    let days = (at.date_naive() - today).num_days();
    let day = match days {
        0 => "hoje".into(),
        1 => "amanhã".into(),
        -1 => "ontem".into(),
        -5..=5 => DAYS[at.weekday().num_days_from_sunday() as usize].into(),
        _ => at.format("%d/%m").to_string(),
    };
    format!("{day} {}", at.format("%H:%M"))
}

/// "em 25 min", "em 3 h" ou o dia, quando é mais longe.
pub fn until(ms: i64, now: i64) -> String {
    match ms - now {
        d if d < MINUTE => "agora".into(),
        d if d < HOUR => format!("em {} min", d / MINUTE),
        d if d < 12 * HOUR => format!("em {} h", (d + HOUR / 2) / HOUR),
        _ => when(ms, now),
    }
}

pub fn ago(ms: i64, now: i64) -> String {
    match now - ms {
        d if d < MINUTE => "agora há pouco".into(),
        d if d < HOUR => format!("há {} min", d / MINUTE),
        d if d < 12 * HOUR => format!("há {} h", (d + HOUR / 2) / HOUR),
        _ => when(ms, now),
    }
}

/// O que a execução deixou, numa linha.
pub fn outcome_text(run: &Run) -> &str {
    let (text, fallback) = match run.status {
        RunStatus::Running => (&run.summary, "Trabalhando…"),
        RunStatus::Error => (&run.error, "Falhou."),
        RunStatus::Ok => (&run.summary, "Terminou sem resumo."),
    };
    if text.is_empty() { fallback } else { text }
}

pub fn verdict(run: &Run) -> &'static str {
    match (run.status, run.verdict) {
        (RunStatus::Running, _) => "rodando",
        (_, Some(Verdict::Partial)) => "parcial",
        (_, Some(Verdict::Failed)) => "falhou",
        (_, Some(Verdict::NeedsYou)) => "precisa de você",
        (RunStatus::Ok, _) => "ok",
        (RunStatus::Error, _) => "falhou",
    }
}

/// Quando, por que e como foi, além do resultado.
pub fn run_facts(run: &Run, now: i64) -> String {
    let trigger = match run.trigger {
        Trigger::Schedule => "agenda",
        Trigger::Manual => "você pediu",
        Trigger::CatchUp => "ao abrir",
        Trigger::Retry => "nova tentativa",
    };
    let mut facts = vec![when(run.at, now), trigger.into()];
    if let Some(end) = run.ended_at {
        let seconds = (end - run.at) / 1000;
        facts.push(if seconds < 60 {
            format!("{seconds} s")
        } else {
            format!("{} min", (seconds + 30) / 60)
        });
    }
    if run.attempts > 1 {
        facts.push(format!("{} tentativas", run.attempts));
    }
    match run.check {
        _ if run.phase.as_deref() == Some("check") => facts.push("conferindo".into()),
        Some(CheckResult::Ok) => facts.push("conferido".into()),
        Some(CheckResult::Failed) => facts.push("reprovado na conferência".into()),
        Some(CheckResult::Unsure) => facts.push("sem conferência".into()),
        None => {}
    }
    facts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_waiting_for_a_yes_comes_before_the_switch() {
        let run = Run { status: RunStatus::Running, chat_id: Some("c".into()), ..Default::default() };
        let mut agent = Agent { enabled: false, runs: vec![run], ..Default::default() };
        assert_eq!(status_of(&agent, &HashSet::new()), Status::Running);
        assert_eq!(status_of(&agent, &HashSet::from(["c".into()])), Status::Waiting);
        agent.runs[0].status = RunStatus::Ok;
        assert_eq!(status_of(&agent, &HashSet::new()), Status::Off);
    }
}
