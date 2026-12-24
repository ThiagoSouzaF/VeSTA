//! A consolidação por uma IA escolhida pela pessoa, pelo botão ou pela agenda: cada projeto vai num pedido
//! [`AskAi`], e a resposta vira páginas no AI Memory e na tela Memória.

use std::{collections::HashSet, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail};
use serde_json::json;
use vesta_contract::{
    ai::{AskAi, Connections, Provider},
    memory::{Consolidation, Note, Run, RunStatus, SetConsolidation},
    new_id, now,
    redact::redact,
};

use crate::{
    Memory,
    consolidate::{self, Batch, Stretch, Waiting},
    notes::{self, NOTES},
    protocol::scope,
    schedule::{next_run, normalize},
    text::clip,
};

const CONFIG: &str = "consolidation";
const WAITING: &str = "memoryToConsolidate";
const TICK: Duration = Duration::from_secs(60);
const TURN: Duration = Duration::from_secs(15 * 60);
const MAX_RUNS: usize = 10;
const MAX_ATTEMPTS: u32 = 3;

pub fn enqueue(memory: &Memory, item: Waiting) -> Result<()> {
    memory.update(WAITING, |list: &mut Vec<Waiting>| {
        if list.iter().all(|w| w.session_id != item.session_id) {
            list.push(item);
        }
    })
}

pub fn forget(memory: &Memory, chat: &str) -> Result<()> {
    memory.update(WAITING, |list: &mut Vec<Waiting>| list.retain(|w| w.chat_id != chat))
}

fn config(memory: &Memory) -> Result<Consolidation> {
    memory.record(CONFIG)
}

pub fn get(memory: &Memory) -> Result<Consolidation> {
    let mut config = config(memory)?;
    config.waiting = memory.record::<Vec<Waiting>>(WAITING)?.len();
    Ok(config)
}

pub fn set(memory: &Memory, change: SetConsolidation) -> Result<Consolidation> {
    let schedule = change.schedule.map(normalize).transpose()?;
    memory.update(CONFIG, |config: &mut Consolidation| {
        if let Some(provider) = change.provider
            && provider != config.provider
        {
            // O modelo era da outra IA.
            config.provider = provider;
            config.model.clear();
        }
        if let Some(model) = change.model {
            config.model = clip(&model, 120);
        }
        if let Some(schedule) = schedule {
            config.schedule = schedule;
        }
        config.next_run_at = next_run(&config.schedule, now());
    })?;
    memory.changed();
    get(memory)
}

/// Ao abrir: execuções que o fechamento interrompeu são encerradas. Um horário perdido roda no primeiro tique.
pub fn recover(memory: &Memory) -> Result<()> {
    memory.update(CONFIG, |config: &mut Consolidation| {
        for run in config.runs.iter_mut().filter(|r| r.status == RunStatus::Running) {
            run.status = RunStatus::Error;
            run.ended_at = Some(now());
            run.error = "O VeSTA fechou durante a consolidação.".into();
        }
        config.next_run_at = config.next_run_at.or_else(|| next_run(&config.schedule, now()));
    })
}

pub async fn clock(memory: Arc<Memory>) {
    let env =
        std::env::var("VESTA_CONSOLIDATION_TICK_MS").ok().and_then(|v| v.parse().ok()).filter(|ms| *ms > 0);
    let period = env.map_or(TICK, Duration::from_millis);
    let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
    loop {
        tick.tick().await;
        if let Err(e) = scheduled(&memory).await {
            memory.fail(&e);
        }
    }
}

pub async fn scheduled(memory: &Arc<Memory>) -> Result<()> {
    let mut current = memory.consolidating.lock().await;
    let config = config(memory)?;
    let busy = current.as_ref().is_some_and(|run| !run.is_finished());
    if busy || config.next_run_at.is_none_or(|at| at > now()) {
        return Ok(());
    }
    memory.update(CONFIG, |c: &mut Consolidation| c.next_run_at = next_run(&c.schedule, now()))?;
    match begin(memory, "schedule").await {
        Ok(Some((_, task))) => *current = Some(task),
        Ok(None) => {}
        Err(e) => {
            let run = Run {
                id: new_id(),
                at: now(),
                ended_at: Some(now()),
                trigger: "schedule".into(),
                provider: config.provider,
                error: e.to_string(),
                ..Default::default()
            };
            save_run(memory, &run)?;
        }
    }
    Ok(())
}

pub async fn run_now(memory: &Arc<Memory>) -> Result<String> {
    let mut current = memory.consolidating.lock().await;
    if current.as_ref().is_some_and(|run| !run.is_finished()) {
        bail!("A consolidação já está rodando");
    }
    let (id, task) = begin(memory, "manual")
        .await?
        .context("Nada para consolidar: nenhuma conversa esperando nem memórias de conversas para juntar")?;
    *current = Some(task);
    Ok(id)
}

fn save_run(memory: &Memory, run: &Run) -> Result<()> {
    memory.update(CONFIG, |config: &mut Consolidation| {
        match config.runs.iter_mut().find(|r| r.id == run.id) {
            Some(old) => *old = run.clone(),
            None => config.runs.insert(0, run.clone()),
        }
        config.runs.truncate(MAX_RUNS);
    })?;
    memory.changed();
    Ok(())
}

/// Lê o trecho no banco, página por página, até passar do começo dele.
fn stretch(memory: &Memory, item: Waiting) -> Result<Option<Stretch>> {
    let Ok(chat) = memory.store.chat(&item.chat_id) else { return Ok(None) };
    let mut messages = Vec::new();
    let mut before = None;
    loop {
        let page = memory.store.messages(&chat.id, before, 100)?;
        let older = page.messages.first().is_some_and(|m| m.created_at < item.started_at - 5000);
        messages.splice(0..0, page.messages);
        before = page.before;
        if older || before.is_none() {
            break;
        }
    }
    let text = consolidate::stretch_text(messages.iter().map(|m| m.as_ref()), &item);
    Ok((!text.is_empty()).then_some(Stretch { item, title: chat.title, text }))
}

/// Junta o que espera e as memórias a revisar, e começa em segundo plano. `None`: nada a fazer.
async fn begin(memory: &Arc<Memory>, trigger: &str) -> Result<Option<(String, tokio::task::JoinHandle<()>)>> {
    let waiting = memory.update(WAITING, |list: &mut Vec<Waiting>| {
        list.retain(|w| memory.store.chat(&w.chat_id).is_ok());
        list.clone()
    })?;
    let mut stretches = Vec::new();
    for item in waiting {
        stretches.extend(stretch(memory, item)?);
    }
    let config = config(memory)?;
    let memories = notes::all(memory)?;
    // Pelo botão vale tudo; pela agenda, só os projetos cujas memórias mudaram desde a última revisão.
    let changed = |project: &str| {
        let since = config.compacted_at.get(project).copied().unwrap_or(0);
        memories.iter().any(|n| {
            n.project_id.as_deref().unwrap_or_default() == project
                && n.updated_at.max(n.created_at) > since
                && matches!(
                    n.kind,
                    vesta_contract::memory::NoteKind::Insight | vesta_contract::memory::NoteKind::Session
                )
        })
    };
    let manual = trigger == "manual";
    let batches = consolidate::batches(stretches, memories.clone(), |p| manual || changed(p));
    if batches.is_empty() {
        return Ok(None);
    }
    check_installed(memory, config.provider).await?;
    let run = Run {
        id: new_id(),
        at: now(),
        trigger: trigger.into(),
        provider: config.provider,
        status: RunStatus::Running,
        stretches: batches.iter().map(|b| b.stretches.len()).sum(),
        reviewed: batches.iter().map(|b| b.pages.len()).sum(),
        ..Default::default()
    };
    save_run(memory, &run)?;
    let id = run.id.clone();
    let task = memory.hub.spawn(execute(memory.clone(), run, config.model, batches));
    Ok(Some((id, task)))
}

/// Sem quem responda pelas conexões, o próprio pedido à IA conta a falha.
async fn check_installed(memory: &Memory, provider: Provider) -> Result<()> {
    if let Ok(found) = memory.hub.ask(Connections::default()).await
        && !found.iter().any(|c| c.provider == provider && c.exe.is_some())
    {
        bail!("A IA escolhida não está instalada (tela Conexões)");
    }
    Ok(())
}

/// Um lote por vez. A primeira falha para a execução; um trecho que falhou três vezes é abandonado.
async fn execute(memory: Arc<Memory>, mut run: Run, model: String, batches: Vec<Batch>) {
    run.status = RunStatus::Ok;
    for batch in batches {
        if let Err(e) = consolidate_batch(&memory, &mut run, &model, &batch).await {
            run.status = RunStatus::Error;
            run.error = clip(&redact(&e.to_string()), 400);
            let failed: HashSet<&str> = batch.stretches.iter().map(|s| s.item.session_id.as_str()).collect();
            let given_up = memory.update(WAITING, |list: &mut Vec<Waiting>| {
                for item in list.iter_mut().filter(|w| failed.contains(w.session_id.as_str())) {
                    item.attempts += 1;
                }
                list.retain(|w| w.attempts < MAX_ATTEMPTS);
            });
            if let Err(e) = given_up {
                memory.fail(&e);
            }
            break;
        }
    }
    run.ended_at = Some(now());
    if let Err(e) = save_run(&memory, &run) {
        memory.fail(&e);
    }
}

async fn consolidate_batch(memory: &Memory, run: &mut Run, model: &str, batch: &Batch) -> Result<()> {
    let project = batch.project.as_deref();
    let name = memory.project(project)?.map(|p| p.name);
    let ask = AskAi::reading(run.provider, model, consolidate::prompt(name.as_deref(), batch));
    let reply = tokio::time::timeout(TURN, memory.hub.ask(ask))
        .await
        .context("A IA demorou demais para consolidar.")??;
    let done: HashSet<String> = batch.stretches.iter().map(|s| s.item.session_id.clone()).collect();
    let finish = |list: &mut Vec<Waiting>| list.retain(|w| !done.contains(&w.session_id));
    // Uma conversa apagada enquanto a IA trabalhava: o conteúdo não deve sobreviver, então a resposta toda sai.
    if batch.stretches.iter().any(|s| memory.store.chat(&s.item.chat_id).is_err()) {
        return memory.update(WAITING, finish);
    }
    let out = consolidate::parse(&reply, &done, &batch.pages)?;
    let existing = notes::all(memory)?;
    let same = |n: &Note, path: &str| n.project_id == batch.project && n.path == path;
    let forget = |path: &str| -> Result<()> {
        for old in existing.iter().filter(|n| same(n, path)) {
            memory.store.delete_doc(NOTES, &old.id)?;
        }
        Ok(())
    };
    for page in &out.written {
        let mut args = scope(project);
        let tier = if page.session_id.is_some() { "episodic" } else { "semantic" };
        args["tier"] = json!(tier);
        args["tags"] = json!(["vesta", page.kind]);
        notes::write_page(memory, args, &page.path, &page.title, &page.body).await?;
        let chat_id = batch
            .stretches
            .iter()
            .find(|s| Some(&s.item.session_id) == page.session_id.as_ref())
            .map(|s| s.item.chat_id.clone());
        let note = Note {
            id: new_id(),
            path: page.path.clone(),
            title: page.title.clone(),
            kind: page.kind,
            project_id: batch.project.clone(),
            chat_id,
            body: page.body.clone(),
            created_at: now(),
            ..Default::default()
        };
        forget(&page.path)?;
        memory.store.save_doc(NOTES, &note.id, &note)?;
        run.pages += 1;
    }
    for path in &out.removed {
        // Uma página que o servidor já não tem simplesmente saiu.
        let _ = notes::delete_page(memory, scope(project), path).await;
        forget(path)?;
        run.removed += 1;
    }
    memory.update(WAITING, finish)?;
    if !batch.pages.is_empty() {
        memory.update(CONFIG, |c: &mut Consolidation| {
            c.compacted_at.insert(batch.project.clone().unwrap_or_default(), now());
        })?;
    }
    save_run(memory, run)
}
