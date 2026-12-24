//! As mudanças de situação de uma quest e das etapas dela, e o que pode rodar agora.

use anyhow::{Result, bail};
use vesta_contract::{now, quests::*};

use crate::model::{MAX_RESULT, log, parallel, text, validate};

fn satisfied(status: StepStatus) -> bool {
    matches!(status, StepStatus::Done | StepStatus::Skipped)
}

/// O que começa agora: dependências cumpridas, dentro das vagas. Nada se a quest não está rodando.
pub fn ready_steps(q: &Quest) -> Vec<String> {
    if q.status != QuestStatus::Running {
        return Vec::new();
    }
    let free = (parallel(Some(q.max_parallel)) as usize).saturating_sub(q.progress().running);
    let met = |d: &String| q.step(d).is_none_or(|s| satisfied(s.status));
    q.steps
        .iter()
        .filter(|s| s.status == StepStatus::Pending && s.depends_on.iter().all(met))
        .take(free)
        .map(|s| s.id.clone())
        .collect()
}

/// Acerta a quest depois de qualquer mudança: terminou, ou parou num erro.
pub fn evaluate(q: &mut Quest) {
    if q.status != QuestStatus::Running {
        return;
    }
    let p = q.progress();
    if p.total > 0 && p.done == p.total {
        q.status = QuestStatus::Done;
        q.pause_reason = None;
        q.summary = summary(q);
        log(q, "Quest concluída.");
    } else if p.running == 0 && ready_steps(q).is_empty() && p.done < p.total {
        q.status = QuestStatus::Paused;
        q.pause_reason = Some(PauseReason::Error);
        log(q, "Pausada: nenhuma etapa pode avançar. Tente de novo ou pule a etapa com problema.");
    }
    q.updated_at = now();
}

fn summary(q: &Quest) -> String {
    let done: Vec<&Step> = q.steps.iter().filter(|s| s.status == StepStatus::Done).collect();
    let skipped = q.steps.iter().filter(|s| s.status == StepStatus::Skipped).count();
    let skipped = if skipped > 0 { format!(", {skipped} pulada(s)") } else { String::new() };
    let mut lines =
        vec![format!("Quest \"{}\" concluída: {} etapa(s) feita(s){skipped}.", q.title, done.len())];
    lines.extend(done.iter().map(|s| {
        let result = s.result.split_whitespace().collect::<Vec<_>>().join(" ");
        let result: String = result.chars().take(220).collect();
        format!("- {} ({}): {result}", s.title, s.provider.id())
    }));
    lines.join("\n")
}

pub fn start(q: &mut Quest) -> Result<()> {
    if q.status != QuestStatus::Draft {
        bail!("Esta quest já foi iniciada");
    }
    validate(&q.steps)?;
    q.status = QuestStatus::Running;
    q.pause_reason = None;
    log(q, "Quest iniciada.");
    Ok(())
}

pub fn pause(q: &mut Quest) -> Result<()> {
    if q.status != QuestStatus::Running {
        bail!("A quest não está rodando");
    }
    q.status = QuestStatus::Paused;
    q.pause_reason = Some(PauseReason::User);
    log(q, "Pausada. As etapas em curso terminam; nenhuma nova começa.");
    Ok(())
}

pub fn resume(q: &mut Quest) -> Result<()> {
    if q.status != QuestStatus::Paused {
        bail!("A quest não está pausada");
    }
    q.status = QuestStatus::Running;
    q.pause_reason = None;
    log(q, "Retomada.");
    Ok(())
}

/// Devolve os chats que precisam parar.
pub fn cancel(q: &mut Quest) -> Result<Vec<String>> {
    if matches!(q.status, QuestStatus::Done | QuestStatus::Cancelled) {
        bail!("A quest já terminou");
    }
    let mut chats = Vec::new();
    for step in q.steps.iter_mut().filter(|s| s.status == StepStatus::Running) {
        chats.extend(step.chat_id.clone());
        step.status = StepStatus::Skipped;
        step.ended_at = Some(now());
        if step.result.is_empty() {
            step.result = "Cancelada.".into();
        }
    }
    q.status = QuestStatus::Cancelled;
    q.pause_reason = None;
    log(q, "Cancelada.");
    Ok(chats)
}

fn step_mut<'a>(q: &'a mut Quest, id: &str) -> &'a mut Step {
    q.steps.iter_mut().find(|s| s.id == id).expect("a etapa foi escolhida nesta quest")
}

/// `id` é de uma etapa da quest.
pub fn begin_step(q: &mut Quest, id: &str, chat: String) {
    let step = step_mut(q, id);
    step.status = StepStatus::Running;
    step.chat_id = Some(chat);
    step.started_at = Some(now());
    step.ended_at = None;
    step.attempts += 1;
    let line = format!("Começou: {} ({}).", step.title, step.provider.id());
    log(q, line);
}

pub fn finish_step(q: &mut Quest, id: &str, result: &str) {
    let step = step_mut(q, id);
    step.status = StepStatus::Done;
    step.result = text(result, MAX_RESULT);
    step.ended_at = Some(now());
    let line = format!("Concluiu: {}.", step.title);
    log(q, line);
}

/// Um erro pausa a quest: a pessoa decide entre tentar de novo e pular. O que já roda continua.
pub fn fail_step(q: &mut Quest, id: &str, reason: &str) {
    let step = step_mut(q, id);
    step.status = StepStatus::Error;
    step.result = text(reason, 600);
    step.ended_at = Some(now());
    let line = format!("Erro em \"{}\": {}", step.title, text(reason, 200));
    log(q, line);
    if q.status == QuestStatus::Running {
        q.status = QuestStatus::Paused;
        q.pause_reason = Some(PauseReason::Error);
    }
}

/// Sem mais erros, uma quest parada por erro volta a andar sozinha.
fn unblock(q: &mut Quest) {
    let stuck = q.status == QuestStatus::Paused && q.pause_reason == Some(PauseReason::Error);
    if stuck && q.progress().errors == 0 {
        q.status = QuestStatus::Running;
        q.pause_reason = None;
        log(q, "Retomada automaticamente.");
    }
}

pub fn retry_step(q: &mut Quest, id: &str) -> Result<()> {
    if q.step(id).is_none_or(|s| s.status != StepStatus::Error) {
        bail!("Só dá para tentar de novo uma etapa com problema");
    }
    let step = step_mut(q, id);
    step.status = StepStatus::Pending;
    step.chat_id = None;
    step.result.clear();
    step.ended_at = None;
    let line = format!("Nova tentativa: {}.", step.title);
    log(q, line);
    unblock(q);
    Ok(())
}

pub fn skip_step(q: &mut Quest, id: &str) -> Result<()> {
    if q.step(id).is_none_or(|s| !matches!(s.status, StepStatus::Error | StepStatus::Pending)) {
        bail!("Só dá para pular uma etapa pendente ou com problema");
    }
    let step = step_mut(q, id);
    step.status = StepStatus::Skipped;
    step.ended_at = Some(now());
    let line = format!("Pulou: {}.", step.title);
    log(q, line);
    unblock(q);
    Ok(())
}

/// O app foi reaberto: nada pode ficar preso em "rodando", e uma quest só anda se a pessoa retomar.
pub fn reconcile(q: &mut Quest) -> bool {
    let stuck: Vec<String> =
        q.steps.iter().filter(|s| s.status == StepStatus::Running).map(|s| s.id.clone()).collect();
    for id in &stuck {
        fail_step(q, id, "A etapa foi interrompida (o aplicativo foi fechado).");
    }
    let mut changed = !stuck.is_empty();
    if let Some(planning) = q.planning.as_mut().filter(|p| p.status == PlanStatus::Running) {
        planning.status = PlanStatus::Error;
        planning.error = Some("O planejamento foi interrompido.".into());
        log(q, "O planejamento foi interrompido.");
        changed = true;
    }
    if q.status == QuestStatus::Running {
        q.status = QuestStatus::Paused;
        let error = changed || q.pause_reason == Some(PauseReason::Error);
        q.pause_reason = Some(if error { PauseReason::Error } else { PauseReason::User });
        log(q, "O aplicativo foi reaberto: retome a quest quando quiser.");
        changed = true;
    }
    changed
}
