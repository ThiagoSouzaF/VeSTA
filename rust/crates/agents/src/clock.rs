//! O que acontece sem ninguém pedir: os horários dos agents e o que eles aprendem quando a pessoa continua a conversa
//! de uma execução.

use std::{collections::HashSet, sync::Arc, time::Duration};

use anyhow::Result;
use serde_json::Value;
use tokio::time::Instant;
use vesta_contract::{
    Event,
    agents::{RunStatus, Trigger},
    chat::{GetChat, Messages, Role, TurnStatus},
};
use vesta_hub::Events;

use crate::{Ctx, run::start};

/// Mesmo com o próximo horário longe, confere de novo: o computador pode ter dormido ou o relógio mudado.
const MAX_SLEEP: Duration = Duration::from_secs(10 * 60);
/// Um horário que não saiu do passado (disco cheio, por exemplo) não vira um laço sem pausa.
const MIN_SLEEP: Duration = Duration::from_secs(1);

/// Ao abrir: fecha o que ficou rodando e marca os próximos horários. Devolve quem perdeu um horário e roda agora.
pub fn recover(ctx: &Ctx) -> Result<HashSet<String>> {
    let mut missed = HashSet::new();
    for mut agent in ctx.all()? {
        let before = agent.clone();
        if agent.recover(ctx.now()) {
            missed.insert(agent.id.clone());
        }
        if agent != before {
            ctx.save(&agent)?;
        }
    }
    Ok(missed)
}

async fn start_due(ctx: &Arc<Ctx>, missed: &mut HashSet<String>) -> Result<()> {
    let now = ctx.now();
    for agent in ctx.all()?.into_iter().filter(|a| a.wake_at().is_some_and(|at| at <= now)) {
        let trigger = if missed.remove(&agent.id) {
            Trigger::CatchUp
        } else if agent.retry_at.is_some_and(|at| at <= now) {
            Trigger::Retry
        } else {
            Trigger::Schedule
        };
        if let Err(e) = start(ctx, &agent.id, trigger).await {
            ctx.edit(&agent.id, |a, now| {
                // Se alguém o pôs para rodar nesse meio tempo, não há erro a anotar.
                if !a.is_running() {
                    a.fail_start(trigger, &format!("{e:#}"), now);
                }
                Ok(())
            })?;
        }
    }
    Ok(())
}

/// Dorme até o próximo horário, ou até algo mudar.
pub async fn run(ctx: Arc<Ctx>, mut missed: HashSet<String>) {
    loop {
        if let Err(e) = start_due(&ctx, &mut missed).await {
            eprintln!("Relógio dos agents: {e:#}");
        }
        let next = ctx.all().unwrap_or_default().iter().filter_map(|a| a.wake_at()).min();
        let Some(next) = next else {
            ctx.wake.notified().await;
            continue;
        };
        let wait = Duration::from_millis(u64::try_from(next - ctx.now()).unwrap_or(0));
        tokio::select! {
            _ = tokio::time::sleep_until(Instant::now() + wait.clamp(MIN_SLEEP, MAX_SLEEP)) => {}
            _ = ctx.wake.notified() => {}
        }
    }
}

/// Um turno depois do fim da execução (a pessoa corrigiu ou pediu mais): vale o que o agent aprendeu nele.
async fn learn_later(ctx: &Ctx, chat: String) -> Result<()> {
    let head = ctx.hub.ask(GetChat(chat.clone())).await?;
    let Some(id) = head.extra.get("agentId").and_then(Value::as_str) else { return Ok(()) };
    if head.extra.contains_key("agentCheck") {
        return Ok(());
    }
    let page = ctx.hub.ask(Messages { chat: chat.clone(), before: None, limit: 1 }).await?;
    let Some(reply) = page.messages.last().filter(|m| m.role == Role::Assistant) else { return Ok(()) };
    let _disk = ctx.lock();
    let mut agent = ctx.load(id)?;
    let run = agent.runs.iter().find(|r| r.chat_id.as_deref() == Some(&chat));
    // Durante a execução quem aprende é ela.
    if run.is_some_and(|r| r.status == RunStatus::Running) {
        return Ok(());
    }
    let run = run.map(|r| r.id.clone());
    if agent.learn(&reply.text, run.as_deref(), "chat", ctx.now()) {
        ctx.save(&agent)?;
        ctx.changed();
    }
    Ok(())
}

pub async fn follow_chats(ctx: Arc<Ctx>, mut events: Events) {
    while let Some(event) = events.recv().await {
        if let Event::TurnEnded { chat, status: TurnStatus::Done } = event
            && let Err(e) = learn_later(&ctx, chat).await
        {
            eprintln!("O agent não leu a conversa: {e:#}");
        }
    }
}
