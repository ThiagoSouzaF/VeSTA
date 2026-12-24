//! Uma execução: um chat próprio, os turnos de correção e a conferência por outra IA.

use std::{
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
};

use anyhow::{Result, bail};
use serde_json::{Value, json};
use vesta_contract::{
    Extra,
    agents::*,
    ai::{Connections, Mode},
    chat::{AskChat, CreateChat, TurnStatus},
    new_id,
    project::{Project, Projects},
    skills::ReadSkill,
};
use vesta_copy as copy;

use crate::Ctx;

const MAX_TITLE: usize = 100;

async fn project_of(ctx: &Ctx, agent: &Agent) -> Result<Option<Project>> {
    let Some(id) = &agent.project_id else { return Ok(None) };
    Ok(ctx.hub.ask(Projects).await?.into_iter().find(|p| p.id == *id))
}

/// O `SKILL.md` sem o cabeçalho.
fn body_of(text: &str) -> &str {
    let text = text.trim_start_matches('\u{feff}');
    let body = text.strip_prefix("---").and_then(|rest| rest.split_once("\n---")).map(|(_, body)| body);
    body.unwrap_or(text).trim()
}

/// As skills do próprio agent; uma apagada ou desligada na biblioteca fica de fora.
async fn skills_of(ctx: &Ctx, agent: &Agent) -> Vec<SkillText> {
    let mut skills = Vec::new();
    for name in &agent.skill_names {
        if let Ok(skill) = ctx.hub.ask(ReadSkill(name.clone())).await
            && skill.meta.enabled
        {
            skills.push(SkillText { name: name.clone(), body: body_of(&skill.text).into() });
        }
    }
    skills
}

/// O chat de uma execução ou conferência: pertence ao agent, por isso não aparece em Conversas.
async fn new_chat(ctx: &Ctx, agent: &Agent, mut request: CreateChat, extra: Value) -> Result<String> {
    let mut fields: Extra = serde_json::from_value(extra)?;
    fields.insert("agentId".into(), agent.id.clone().into());
    request.provider = agent.provider;
    request.title = request.title.chars().take(MAX_TITLE).collect();
    request.extra = fields;
    request.forget = !agent.memory;
    Ok(ctx.hub.ask(request).await?.id)
}

/// Começa uma execução e responde sem esperar por ela.
pub async fn start(ctx: &Arc<Ctx>, id: &str, trigger: Trigger) -> Result<Started> {
    let agent = ctx.load(id)?;
    let connections = ctx.hub.ask(Connections::default()).await?;
    if !connections.iter().any(|c| c.provider == agent.provider && c.exe.is_some()) {
        bail!("A IA deste agent não está instalada (tela Conexões)");
    }
    let project = project_of(ctx, &agent).await?;
    let run = new_id();
    // A execução entra no diário antes de qualquer espera: é a trava contra outra ao mesmo tempo.
    let agent = ctx.edit(id, |a, at| {
        if a.is_running() {
            bail!("Este agent já está rodando");
        }
        a.push_run(Run { id: run.clone(), at, trigger, status: RunStatus::Running, ..Default::default() });
        a.reschedule(at);
        Ok(())
    })?;
    let at = agent.last_run_at.unwrap_or_default();
    match open(ctx, &agent, project.as_ref(), at).await {
        Ok((chat, prompt)) => {
            ctx.edit(id, |a, _| {
                if let Some(r) = a.run_mut(&run) {
                    r.chat_id = Some(chat.clone());
                }
                Ok(())
            })?;
            let started = Started { run: run.clone(), chat: chat.clone() };
            ctx.hub.spawn(drive(ctx.clone(), agent.id, run, chat, prompt));
            Ok(started)
        }
        Err(e) => {
            finish(ctx, id, &run, End::error(format!("{e:#}"), ""));
            Err(e)
        }
    }
}

async fn open(ctx: &Ctx, agent: &Agent, project: Option<&Project>, at: i64) -> Result<(String, String)> {
    let when = chrono::DateTime::from_timestamp_millis(at).unwrap_or_default().with_timezone(&chrono::Local);
    let request = CreateChat {
        model: agent.model.clone(),
        mode: agent.mode,
        project_id: project.map(|p| p.id.clone()),
        title: format!("{} · {}", agent.name, when.format("%d/%m/%Y, %H:%M")),
        ..Default::default()
    };
    let extra = if agent.skills { json!({}) } else { json!({ "skills": false }) };
    let chat = new_chat(ctx, agent, request, extra).await?;
    let skills = skills_of(ctx, agent).await;
    let context =
        PromptContext { project_name: project.map_or("", |p| &p.name), skills: &skills, standalone: false };
    Ok((chat, build_prompt(agent, at, &context)))
}

fn finish(ctx: &Ctx, id: &str, run: &str, end: End) {
    // Fechando o app, a execução fica "rodando" e é encerrada com o motivo certo na próxima abertura.
    if ctx.closing.load(Ordering::SeqCst) {
        return;
    }
    let done = ctx.edit(id, |a, now| {
        a.finish(run, end, now);
        Ok(())
    });
    if let Err(e) = done {
        eprintln!("Não deu para gravar o fim da execução: {e:#}");
    }
}

async fn drive(ctx: Arc<Ctx>, id: String, run: String, chat: String, prompt: String) {
    let end = turns(&ctx, &id, &run, chat, prompt).await;
    finish(&ctx, &id, &run, end.unwrap_or_else(|e| End::error(format!("{e:#}"), "")));
}

async fn turns(ctx: &Ctx, id: &str, run: &str, chat: String, mut text: String) -> Result<End> {
    let mut attempts = 1;
    loop {
        let reply = ctx.hub.ask(AskChat { chat: chat.clone(), text }).await?;
        if reply.status == TurnStatus::Cancelled {
            // Parada pela pessoa: não se tenta de novo sozinho.
            let mut end = End::error("Você parou a execução.", reply.text.clone());
            end.stopped = true;
            return Ok(end);
        }
        if reply.status != TurnStatus::Done || reply.text.is_empty() {
            let error = reply.error.clone().unwrap_or_else(|| "A execução foi interrompida.".into());
            return Ok(End::error(error, reply.text.clone()));
        }
        let agent = ctx.load(id)?;
        let checks = agent.check && !agent.criteria.is_empty();
        let mut step = after_reply(&reply.text, attempts, checks);
        let mut check = None;
        if !matches!(step, Step::Finish(_)) {
            ctx.edit(id, |a, now| {
                a.learn(&reply.text, Some(run), "run", now);
                Ok(())
            })?;
        }
        if step == Step::Check {
            let (result, note) = review(ctx, &agent, run, &reply.text).await;
            check = Some(result);
            step = after_check(result, note, attempts);
        }
        match step {
            Step::Retry { reason } => {
                attempts += 1;
                ctx.edit(id, |a, _| {
                    if let Some(r) = a.run_mut(run) {
                        (r.attempts, r.phase, r.check) = (attempts, None, check.or(r.check));
                    }
                    Ok(())
                })?;
                text = retry_prompt(&reason, attempts, check.is_some());
            }
            Step::Finish(outcome) => {
                return Ok(End { outcome, reply: reply.text.clone(), check, stopped: false });
            }
            Step::Check => unreachable!("a conferência já virou outro passo"),
        }
    }
}

/// A conferência independente: um chat novo, sem a memória do trabalho, numa cópia descartável com acesso total; sem a
/// cópia, só lendo a pasta de verdade. Sem conferência possível o ok do agent vale, marcado como não conferido.
async fn review(ctx: &Ctx, agent: &Agent, run: &str, answer: &str) -> (CheckResult, String) {
    match try_review(ctx, agent, run, answer).await {
        Ok(found) => found,
        Err(e) => (CheckResult::Unsure, format!("{e:#}")),
    }
}

async fn try_review(ctx: &Ctx, agent: &Agent, run: &str, answer: &str) -> Result<(CheckResult, String)> {
    let project = project_of(ctx, agent).await?;
    let source = match &project {
        Some(p) => PathBuf::from(&p.path),
        None => {
            std::fs::create_dir_all(&ctx.workspace)?;
            ctx.workspace.clone()
        }
    };
    let temp = ctx.temp.clone();
    let copy = tokio::task::spawn_blocking(move || copy::make(&source, &temp).ok()).await?;
    let request = CreateChat {
        model: check_model(agent),
        mode: if copy.is_some() { Mode::Edit } else { Mode::Read },
        project_id: project.as_ref().map(|p| p.id.clone()),
        title: format!("Conferência · {}", agent.name),
        ..Default::default()
    };
    let mut extra = json!({ "agentCheck": run, "skills": false });
    if let Some(copy) = &copy {
        extra["workdir"] = copy.dir.to_string_lossy().into_owned().into();
    }
    let chat = new_chat(ctx, agent, request, extra).await?;
    ctx.edit(&agent.id, |a, _| {
        if let Some(r) = a.run_mut(run) {
            (r.phase, r.check_chat_id) = (Some("check".into()), Some(chat.clone()));
        }
        Ok(())
    })?;
    let name = project.as_ref().map_or("", |p| &p.name);
    let text = check_prompt(agent, answer, name, copy.is_some());
    let reply = ctx.hub.ask(AskChat { chat, text }).await;
    tokio::task::spawn_blocking(move || drop(copy)).await?;
    let reply = reply?;
    if reply.status != TurnStatus::Done || reply.text.is_empty() {
        return Ok((CheckResult::Unsure, String::new()));
    }
    Ok(check_of(&reply.text))
}
