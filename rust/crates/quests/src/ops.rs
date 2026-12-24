//! O que as telas e as ferramentas pedem de uma quest.

use anyhow::{Result, bail};
use vesta_contract::{Event, event::Domain, new_id, now, project::Projects, quests::*};

use crate::{
    brief, edit,
    engine::{DOCS, Engine},
    flow, model,
};

const MAX_TITLE: usize = 120;
const MAX_TEXT: usize = 8000;

pub async fn create(engine: &Engine, CreateQuest(new): CreateQuest) -> Result<Quest> {
    let _guard = engine.lock().await;
    let title = model::text(&new.title, MAX_TITLE);
    if title.is_empty() {
        bail!("Dê um título à quest");
    }
    let mut q = Quest {
        id: new_id(),
        title,
        max_parallel: model::parallel(new.max_parallel),
        created_at: now(),
        auto_start: new.auto_start && new.planner.is_some(),
        ..Default::default()
    };
    let patch = UpdateQuest {
        goal: Some(new.goal),
        guidelines: Some(new.guidelines),
        project_id: Some(new.project_id),
        steps: (!new.steps.is_empty()).then_some(new.steps),
        ..Default::default()
    };
    apply(engine, &mut q, patch).await?;
    if q.goal.is_empty() && q.steps.is_empty() {
        bail!("Descreva o objetivo da quest");
    }
    model::log(&mut q, "Quest criada.");
    match new.planner {
        Some((provider, chosen)) => engine.plan(&mut q, provider, &chosen).await?,
        // Sem IA instalada o chat é aberto depois, pela tela da quest.
        None if engine.usable().await?.is_empty() => {}
        None => {
            engine.ensure_lead(&mut q, None, "").await?;
        }
    }
    engine.save(&mut q)?;
    Ok(q)
}

async fn apply(engine: &Engine, q: &mut Quest, patch: UpdateQuest) -> Result<()> {
    if let Some(title) = patch.title.map(|t| model::text(&t, MAX_TITLE)).filter(|t| !t.is_empty()) {
        q.title = title;
    }
    if let Some(goal) = patch.goal {
        q.goal = model::text(&goal, MAX_TEXT);
    }
    if let Some(guidelines) = patch.guidelines {
        q.guidelines = model::text(&guidelines, MAX_TEXT);
    }
    if let Some(project) = patch.project_id {
        let project = project.filter(|p| !p.is_empty());
        if let Some(id) = &project
            && !engine.hub.ask(Projects).await?.iter().any(|p| p.id == *id)
        {
            bail!("Projeto inválido");
        }
        q.project_id = project;
    }
    if let Some(wanted) = patch.max_parallel {
        q.max_parallel = model::parallel(Some(wanted));
    }
    if let Some(specs) = patch.steps {
        if q.status != QuestStatus::Draft {
            bail!("O plano só pode ser editado antes de iniciar");
        }
        let steps = model::new_plan(&specs);
        if !steps.is_empty() {
            model::validate(&steps)?;
        }
        q.steps = steps;
    }
    Ok(())
}

/// Lê, muda e grava uma quest, seguindo com as etapas se `advance`.
async fn change(
    engine: &Engine,
    id: &str,
    advance: bool,
    with: impl FnOnce(&mut Quest) -> Result<()>,
) -> Result<Quest> {
    let _guard = engine.lock().await;
    let mut q = engine.get(id)?;
    with(&mut q)?;
    if advance && q.status == QuestStatus::Running {
        engine.advance(&mut q).await?;
    }
    engine.save(&mut q)?;
    Ok(q)
}

pub async fn update(engine: &Engine, patch: UpdateQuest) -> Result<Quest> {
    let _guard = engine.lock().await;
    let mut q = engine.get(&patch.id)?;
    if matches!(q.status, QuestStatus::Done | QuestStatus::Cancelled) {
        bail!("Esta quest já terminou");
    }
    apply(engine, &mut q, patch).await?;
    engine.save(&mut q)?;
    Ok(q)
}

pub async fn replan(engine: &Engine, request: Replan) -> Result<Quest> {
    let _guard = engine.lock().await;
    let mut q = engine.get(&request.id)?;
    if q.status != QuestStatus::Draft {
        bail!("Só dá para planejar antes de iniciar");
    }
    if q.planning_running() {
        bail!("O planejamento já está em andamento");
    }
    engine.plan(&mut q, request.provider, &request.model).await?;
    Ok(q)
}

pub async fn start(engine: &Engine, StartQuest(id): StartQuest) -> Result<Quest> {
    change(engine, &id, true, |q| {
        if q.planning_running() {
            bail!("Aguarde o planejamento terminar");
        }
        flow::start(q)
    })
    .await
}

pub async fn pause(engine: &Engine, PauseQuest(id): PauseQuest) -> Result<Quest> {
    change(engine, &id, false, flow::pause).await
}

pub async fn resume(engine: &Engine, ResumeQuest(id): ResumeQuest) -> Result<Quest> {
    change(engine, &id, true, flow::resume).await
}

pub async fn cancel(engine: &Engine, CancelQuest(id): CancelQuest) -> Result<Quest> {
    let _guard = engine.lock().await;
    let mut q = engine.get(&id)?;
    let planner = q.planning.as_mut().filter(|p| p.status == PlanStatus::Running).map(|p| {
        p.status = PlanStatus::Error;
        p.error = Some("Cancelado.".into());
        p.chat_id.clone()
    });
    let mut chats = flow::cancel(&mut q)?;
    chats.extend(planner);
    engine.save(&mut q)?;
    for chat in chats {
        engine.stop(&chat).await;
    }
    Ok(q)
}

pub async fn delete(engine: &Engine, DeleteQuest(id): DeleteQuest) -> Result<()> {
    let _guard = engine.lock().await;
    let q = engine.get(&id)?;
    if q.status == QuestStatus::Running || q.planning_running() {
        bail!("Cancele a quest antes de excluir");
    }
    engine.store.delete_doc(DOCS, &id)?;
    engine.hub.emit(Event::Changed(Domain::Quests));
    Ok(())
}

pub async fn retry(engine: &Engine, r: RetryStep) -> Result<Quest> {
    change(engine, &r.id, true, |q| flow::retry_step(q, &r.step)).await
}

pub async fn skip(engine: &Engine, r: SkipStep) -> Result<Quest> {
    change(engine, &r.id, true, |q| flow::skip_step(q, &r.step)).await
}

pub async fn update_step(engine: &Engine, r: UpdateStep) -> Result<Quest> {
    let usable = engine.usable().await?;
    change(engine, &r.id, true, |q| edit::update_step(q, &r.step, r.change, &usable, &r.by)).await
}

pub async fn add_step(engine: &Engine, r: AddStep) -> Result<Quest> {
    let usable = engine.usable().await?;
    change(engine, &r.id, true, |q| edit::add_step(q, r.spec, &usable, &r.by)).await
}

pub async fn remove_step(engine: &Engine, r: RemoveStep) -> Result<Quest> {
    change(engine, &r.id, true, |q| edit::remove_step(q, &r.step, &r.by)).await
}

pub async fn log(engine: &Engine, r: LogQuest) -> Result<()> {
    change(engine, &r.id, false, |q| {
        model::log(q, &r.text);
        Ok(())
    })
    .await?;
    Ok(())
}

pub async fn chat(engine: &Engine, QuestChat(id): QuestChat) -> Result<String> {
    let _guard = engine.lock().await;
    let mut q = engine.get(&id)?;
    let chat = engine.ensure_lead(&mut q, None, "").await?;
    engine.save(&mut q)?;
    Ok(chat.id)
}

/// `None` em qualquer outro chat, e no turno de planejamento, cujo pedido já traz a quest.
pub fn brief(engine: &Engine, QuestBrief { chat }: QuestBrief) -> Result<Option<String>> {
    let head = engine.store.chat(&chat)?;
    let text = |key| head.extra.get(key).and_then(|v| v.as_str());
    let (Some("lead"), Some(id)) = (text("questRole"), text("questId")) else { return Ok(None) };
    let Some(q) = engine.store.doc::<Quest>(DOCS, id)? else { return Ok(None) };
    let planning = q.planning_running() && q.planning.as_ref().is_some_and(|p| p.chat_id == chat);
    Ok((!planning).then(|| brief::lead_brief(&engine.store, &q)))
}
