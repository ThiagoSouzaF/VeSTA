//! As quests no celular, e o "sim" no computador antes de uma etapa rodar com acesso completo.
//!
//! Uma quest é aprovada para um conjunto de etapas em acesso completo (a assinatura delas): começar de novo com as
//! mesmas não pergunta; qualquer mudança no que roda com acesso completo (etapa nova, outra IA, título ou
//! instruções) pergunta.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use vesta_contract::{
    ai::{Mode, Provider},
    quests::*,
};

use crate::{
    allow::QuestCall,
    calls::{Who, full_access},
    refusal::{Refusal, clean},
    server::Server,
};

fn to_run(quest: &Quest) -> impl Iterator<Item = &Step> {
    let finished = |s: &Step| matches!(s.status, StepStatus::Done | StepStatus::Skipped);
    quest.steps.iter().filter(move |s| s.mode == Mode::Edit && !finished(s))
}

fn signature(quest: &Quest) -> String {
    let steps: Vec<_> = to_run(quest).map(|s| (&s.id, &s.title, &s.instructions, s.provider)).collect();
    format!("{:x}", Sha256::digest(json!(steps).to_string()))
}

/// Guarda que o que esta quest roda com acesso completo já teve o "sim".
fn remember(server: &Server, quest: &Quest) {
    server.core.approve_quest(&quest.id, signature(quest));
}

fn approved(server: &Server, quest: &Quest) -> bool {
    server.core.quest_approval(&quest.id).is_some_and(|s| s == signature(quest))
}

async fn get(server: &Server, id: &str) -> Result<Quest, Refusal> {
    Ok(server.core.hub.ask(GetQuest(id.into())).await?)
}

/// Pergunta e confere que o plano é o mesmo que foi perguntado: a IA ou a tela podem tê-lo mudado na espera.
async fn confirm(server: &Server, who: &Who<'_>, what: &str, asked: &Quest) -> Result<(), Refusal> {
    full_access(server, who, what).await?;
    if signature(&get(server, &asked.id).await?) != signature(asked) {
        return Err(Refusal::new(409, "O plano da quest mudou enquanto esperava. Confira e tente de novo."));
    }
    Ok(())
}

/// Antes de começar, retomar ou repetir: etapas em acesso completo podem ter vindo da IA que planejou.
async fn before_running(server: &Server, who: &Who<'_>, id: &str) -> Result<(), Refusal> {
    let quest = get(server, id).await?;
    let count = to_run(&quest).count();
    if count == 0 || approved(server, &quest) {
        return Ok(());
    }
    let what = format!("à quest \"{}\" ({count} etapa(s) em acesso completo)", quest.title);
    confirm(server, who, &what, &quest).await?;
    remember(server, &quest);
    Ok(())
}

async fn create(server: &Server, who: &Who<'_>, mut new: NewQuest) -> Result<(), Refusal> {
    // Do celular, uma etapa sem modo pede permissão.
    new.steps.iter_mut().for_each(|s| s.mode = s.mode.or(Some(Mode::Ask)));
    let full = new.steps.iter().any(|s| s.mode == Some(Mode::Edit));
    if full {
        full_access(server, who, &format!("a etapas da quest \"{}\"", new.title)).await?;
    }
    let quest = server.core.hub.ask(CreateQuest(new)).await?;
    if full {
        remember(server, &quest);
    }
    Ok(())
}

async fn add_step(server: &Server, who: &Who<'_>, id: String, mut spec: StepSpec) -> Result<(), Refusal> {
    let safe = if spec.provider == Some(Provider::Drael) { Mode::Read } else { Mode::Ask };
    spec.mode = spec.mode.or(Some(safe));
    let mut keep = false;
    if spec.mode == Some(Mode::Edit) {
        let quest = get(server, &id).await?;
        // O "sim" cobre esta etapa, não as mudanças que ninguém aprovou antes.
        keep = approved(server, &quest) || to_run(&quest).next().is_none();
        let title = spec.title.as_deref().unwrap_or_default();
        confirm(server, who, &format!("à etapa \"{title}\" da quest \"{}\"", quest.title), &quest).await?;
    }
    let quest = server.core.hub.ask(AddStep { id, spec, by: String::new() }).await?;
    if keep {
        remember(server, &quest);
    }
    Ok(())
}

async fn update_step(
    server: &Server,
    who: &Who<'_>,
    id: String,
    step: String,
    change: StepSpec,
) -> Result<(), Refusal> {
    let quest = get(server, &id).await?;
    let current = quest.step(&step);
    let full = change.mode.or(current.map(|s| s.mode)) == Some(Mode::Edit);
    // Mudar o que uma etapa em acesso completo faz também muda o que roda com acesso completo.
    let differs = current.is_none_or(|s| {
        s.mode != Mode::Edit
            || change.provider.is_some_and(|p| p != s.provider)
            || change.title.as_ref().is_some_and(|t| *t != s.title)
            || change.instructions.as_ref().is_some_and(|i| *i != s.instructions)
    });
    let mut keep = false;
    if full && differs {
        keep = approved(server, &quest) || to_run(&quest).all(|s| s.id == step);
        let title = current.map(|s| s.title.as_str()).or(change.title.as_deref()).unwrap_or_default();
        let what = format!("à etapa \"{title}\" da quest \"{}\"", quest.title);
        confirm(server, who, &what, &quest).await?;
    }
    let quest = server.core.hub.ask(UpdateStep { id, step, change, by: String::new() }).await?;
    if keep {
        remember(server, &quest);
    }
    Ok(())
}

pub async fn run(server: &Server, who: &Who<'_>, call: QuestCall) -> Result<Value, Refusal> {
    let hub = &server.core.hub;
    match call {
        QuestCall::Create(new) => create(server, who, *new).await?,
        QuestCall::Replan { id, provider, model } => {
            hub.ask(Replan { id, provider, model }).await?;
        }
        QuestCall::Start { id, max_parallel } => {
            before_running(server, who, &id).await?;
            if max_parallel.is_some() {
                hub.ask(UpdateQuest { id: id.clone(), max_parallel, ..Default::default() }).await?;
            }
            hub.ask(StartQuest(id)).await?;
        }
        QuestCall::Resume { id } => {
            before_running(server, who, &id).await?;
            hub.ask(ResumeQuest(id)).await?;
        }
        QuestCall::Retry { id, step } => {
            before_running(server, who, &id).await?;
            hub.ask(RetryStep { id, step }).await?;
        }
        QuestCall::Pause { id } => {
            hub.ask(PauseQuest(id)).await?;
        }
        QuestCall::Cancel { id } => {
            hub.ask(CancelQuest(id)).await?;
        }
        QuestCall::Skip { id, step } => {
            hub.ask(SkipStep { id, step }).await?;
        }
        QuestCall::UpdateStep { id, step, change } => update_step(server, who, id, step, *change).await?,
        QuestCall::AddStep { id, spec } => add_step(server, who, id, *spec).await?,
        QuestCall::RemoveStep { id, step } => {
            hub.ask(RemoveStep { id, step, by: String::new() }).await?;
        }
    }
    Ok(json!({ "ok": true }))
}

/// Uma quest como o celular a lê: sem o diário nem campos que ele não usa.
pub fn view(quest: &Quest) -> Value {
    let mut quest = quest.clone();
    quest.extra.clear();
    quest.log.clear();
    for step in &mut quest.steps {
        step.extra.clear();
    }
    if let Some(planning) = &mut quest.planning {
        planning.extra.clear();
        planning.error = planning.error.as_deref().map(clean);
    }
    json!(quest)
}
