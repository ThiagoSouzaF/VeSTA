//! Como uma skill ou um agent tem andado, sem IA: os usos, o que a pessoa disse depois, as falhas. É o que decide o que
//! pede revisão e o que a IA do refino recebe.

use std::sync::LazyLock;

use regex::Regex;
use vesta_contract::{
    agents::{Agent, Agents, LessonStatus, Run, RunStatus},
    chat::{ChatHead, GetChat, Message, Messages, Role, TurnStatus},
    redact::redact,
    refine::{Candidate, Signals, Target},
    skills::{SkillMeta, Skills},
};

use crate::Ctx;

/// Usos sem problema que já valem uma olhada.
const REVIEW_USES: u32 = 5;
/// Quantas mensagens do fim de um chat servem de evidência.
const PAGE: usize = 100;

static CORRECTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^\s*(n[ãa]o[\s,.!]|n[ãa]o$|errad|est[áa] errad|na verdade|refa[çc]a|de novo|corrij|faltou|esqueceu|pare\b|para com|n[ãa]o era (isso|assim)|era pra|deveria|wrong|no[,.! ]|that'?s not|actually|redo|try again)",
    )
    .expect("regex fixa")
});

/// O que a pessoa diz logo depois de uma resposta que deu errado: o sinal mais forte que existe.
pub fn is_correction(text: &str) -> bool {
    CORRECTION.is_match(text)
}

/// Sem segredos, numa linha, com no máximo `max` caracteres.
pub fn clip(text: &str, max: usize) -> String {
    let line = redact(text).split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }
    let cut: String = line.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
}

/// Um uso de uma skill num chat.
pub struct Use {
    pub at: i64,
    pub title: String,
    pub ask: String,
    pub reply: String,
    pub error: String,
    pub next: String,
    pub corrected: bool,
}

/// O pedido daquele momento, a resposta e o que a pessoa disse em seguida.
pub fn use_of<M: AsRef<Message>>(title: &str, messages: &[M], at: i64) -> Option<Use> {
    let asked = messages.iter().rposition(|m| {
        let m = m.as_ref();
        m.role == Role::User && m.created_at <= at + 1000
    })?;
    let after = || messages[asked + 1..].iter().map(AsRef::as_ref);
    let reply = after().find(|m| m.role == Role::Assistant);
    let next = after().find(|m| m.role == Role::User);
    let error = match reply {
        Some(r) if r.error.is_some() => clip(r.error.as_deref().unwrap_or_default(), 200),
        Some(r) if r.status == TurnStatus::Cancelled => "interrompida".into(),
        Some(r) if r.status == TurnStatus::Error => "falhou".into(),
        _ => String::new(),
    };
    Some(Use {
        at,
        title: clip(title, 80),
        ask: clip(&messages[asked].as_ref().text, 500),
        reply: clip(reply.map_or("", |r| &r.text), 700),
        error,
        next: next.map(|m| clip(&m.text, 400)).unwrap_or_default(),
        corrected: next.is_some_and(|m| is_correction(&m.text)),
    })
}

/// Chats que a pessoa não vê (ou os do próprio refino) não dizem nada sobre como uma skill foi.
fn is_hidden(chat: &ChatHead) -> bool {
    ["skillDraft", "memoryConsolidation", "refine", "refineRun"]
        .iter()
        .any(|key| chat.extra.get(*key).is_some_and(|v| !v.is_null() && v != false))
}

/// Os usos depois de `since`, o mais recente primeiro. Um chat apagado ou escondido fica de fora.
pub async fn skill_uses(ctx: &Ctx, meta: &SkillMeta, since: i64) -> Vec<Use> {
    let mut uses = Vec::new();
    for recent in meta.recent.iter().filter(|r| r.at > since) {
        let Ok(chat) = ctx.hub.ask(GetChat(recent.chat_id.clone())).await else { continue };
        if is_hidden(&chat) {
            continue;
        }
        let request = Messages { chat: chat.id, before: None, limit: PAGE };
        if let Ok(page) = ctx.hub.ask(request).await {
            uses.extend(use_of(&chat.title, &page.messages, recent.at));
        }
    }
    uses
}

/// O que a pessoa escreveu no chat de uma execução depois do pedido que a começou.
pub async fn said_after(ctx: &Ctx, run: &Run) -> Vec<String> {
    let Some(chat) = run.chat_id.clone() else { return Vec::new() };
    let request = Messages { chat, before: None, limit: PAGE };
    let Ok(page) = ctx.hub.ask(request).await else { return Vec::new() };
    let mut said = page.messages.iter().filter(|m| m.role == Role::User);
    // Numa página cortada o pedido inicial já ficou para trás.
    if page.before.is_none() {
        said.next();
    }
    said.map(|m| m.text.clone()).collect()
}

pub async fn skill_signals(ctx: &Ctx, meta: &SkillMeta) -> Signals {
    let mut signals = Signals { since: meta.reviewed_at, ..Default::default() };
    for used in skill_uses(ctx, meta, meta.reviewed_at).await {
        signals.uses += 1;
        if !used.error.is_empty() {
            signals.errors += 1;
        } else if used.corrected {
            signals.corrections += 1;
        }
    }
    signals
}

pub async fn agent_signals(ctx: &Ctx, agent: &Agent) -> Signals {
    let since = agent.reviewed_at;
    let mut signals = Signals { since, ..Default::default() };
    for run in agent.runs.iter().filter(|r| r.at > since && r.status != RunStatus::Running) {
        signals.uses += 1;
        signals.errors += u32::from(run.status == RunStatus::Error);
        signals.corrections += u32::from(said_after(ctx, run).await.iter().any(|t| is_correction(t)));
    }
    let pending = |l: &&vesta_contract::agents::Lesson| l.status == LessonStatus::Pending && l.at > since;
    signals.pending = agent.lessons.iter().filter(pending).count() as u32;
    signals
}

/// O quanto uma revisão é pedida (0: agora não).
fn skill_weight(s: Signals) -> u32 {
    match s.corrections + s.errors {
        0 => u32::from(s.uses >= REVIEW_USES),
        bad => 10 * bad + s.uses,
    }
}

fn agent_weight(s: Signals) -> u32 {
    match s.corrections + s.errors {
        0 if s.pending >= 2 => s.pending,
        0 => 0,
        bad => 10 * bad + s.pending,
    }
}

/// O que pede revisão agora, o mais urgente primeiro. Proposta esperando ou skill desligada nunca.
pub async fn candidates(ctx: &Ctx) -> anyhow::Result<Vec<Candidate>> {
    let mut out = Vec::new();
    for skill in ctx.hub.ask(Skills).await?.skills {
        if !skill.enabled || skill.proposal.is_some() {
            continue;
        }
        let signals = skill_signals(ctx, &skill).await;
        let (label, target) = (format!("/{}", skill.name), Target::skill(skill.name));
        out.push(Candidate { target, label, weight: skill_weight(signals), signals });
    }
    for agent in ctx.hub.ask(Agents).await? {
        if agent.proposal.is_some() {
            continue;
        }
        let signals = agent_signals(ctx, &agent).await;
        let target = Target::agent(agent.id.clone());
        out.push(Candidate { target, label: agent.name, weight: agent_weight(signals), signals });
    }
    out.retain(|c| c.weight > 0);
    out.sort_by_key(|c| std::cmp::Reverse(c.weight));
    Ok(out)
}
