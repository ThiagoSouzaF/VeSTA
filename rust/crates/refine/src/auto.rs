//! O refino automático: no horário, ou no "Revisar agora", o que pede revisão vai à IA escolhida num chat escondido. O
//! que ela propuser espera o sim como qualquer proposta; de um jeito ou de outro o item conta como revisado.

use std::{pin::pin, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail};
use vesta_contract::{
    Event, Extra,
    agents::{MarkAgentReviewed, next_run, normalize_schedule},
    ai::{Mode, Provider},
    chat::*,
    event::Domain,
    memory::RunStatus,
    new_id,
    redact::redact,
    refine::*,
    skills::{MarkSkillReviewed, Skills},
};

use crate::{Ctx, evidence::candidates, locked, serve};

const RECORD: &str = "refineAuto";
const MAX_RUNS: usize = 10;
const MAX_MODEL: usize = 120;
const TURN: Duration = Duration::from_secs(10 * 60);
/// Com o próximo horário longe, confere de novo: o computador pode ter dormido.
const MAX_SLEEP: Duration = Duration::from_secs(10 * 60);
const MIN_SLEEP: Duration = Duration::from_secs(1);

const AUTO: &str = r#"## Revisão automática
Esta é uma revisão agendada: a pessoa não está acompanhando e não vai responder. Não faça perguntas.
- Proponha (pela `vesta_refine_propose`) só se a evidência mostrar um problema real: uma correção da pessoa, um erro, uma falha que se repete, lições esperando que já deveriam estar na tarefa.
- Prefira uma mudança pequena e certeira a reescrever tudo. A pessoa vai revisar depois.
- Se não houver motivo claro, não proponha e responda só "Sem mudança: <o motivo, numa frase>"."#;

fn load(ctx: &Ctx) -> RefineAuto {
    // Um registro ausente, nulo ou ilegível vale o padrão: desligado.
    let saved = ctx.store.record::<Option<RefineAuto>>(RECORD).ok().flatten().flatten();
    let mut auto = saved.unwrap_or_default();
    if !PER_RUN.contains(&auto.per_run) {
        auto.per_run = RefineAuto::default().per_run;
    }
    auto
}

/// Lê, muda e grava o registro sem que outro entre no meio.
fn edit<T>(ctx: &Ctx, change: impl FnOnce(&mut RefineAuto) -> Result<T>) -> Result<T> {
    let _one = locked(&ctx.record);
    let mut auto = load(ctx);
    let out = change(&mut auto)?;
    auto.runs.truncate(MAX_RUNS);
    ctx.store.save_record(RECORD, &auto)?;
    ctx.hub.emit(Event::Changed(Domain::Refine));
    Ok(out)
}

fn reschedule(auto: &mut RefineAuto, now: i64) {
    auto.next_run_at = auto.enabled.then(|| next_run(&auto.schedule, now)).flatten();
}

/// Ao abrir: fecha a revisão que ficou pela metade e marca o próximo horário. Um horário perdido roda já.
pub fn recover(ctx: &Ctx) -> Result<()> {
    let now = ctx.now();
    edit(ctx, |auto| {
        for run in auto.runs.iter_mut().filter(|r| r.status == RunStatus::Running) {
            run.status = RunStatus::Error;
            run.ended_at = Some(now);
            run.error = "O VeSTA fechou durante a revisão.".into();
        }
        if auto.next_run_at.is_none() {
            reschedule(auto, now);
        }
        Ok(())
    })
}

pub fn serve_all(ctx: &Arc<Ctx>) {
    serve(ctx, |c, _: RefineCandidates| async move { candidates(&c).await });
    serve(ctx, |c, _: RefineAutoStatus| async move { Ok(load(&c)) });
    serve(ctx, |c, r: SetRefineAuto| async move { configure(&c, r) });
    serve(ctx, |c, _: RunRefineAuto| async move { run(&c, "manual").await?.context("Nada para revisar") });
}

fn configure(ctx: &Ctx, change: SetRefineAuto) -> Result<RefineAuto> {
    let now = ctx.now();
    let auto = edit(ctx, |auto| {
        if let Some(provider) = change.provider
            && provider != auto.provider
        {
            (auto.provider, auto.model) = (provider, String::new());
        }
        if let Some(model) = change.model {
            auto.model = model.chars().take(MAX_MODEL).collect();
        }
        if let Some(schedule) = change.schedule {
            auto.schedule = normalize_schedule(schedule)?;
        }
        if let Some(per_run) = change.per_run.filter(|n| PER_RUN.contains(n)) {
            auto.per_run = per_run;
        }
        if let Some(enabled) = change.enabled {
            auto.enabled = enabled;
        }
        reschedule(auto, now);
        Ok(auto.clone())
    })?;
    ctx.wake.notify_one();
    Ok(auto)
}

/// Começa uma revisão e responde o id sem esperar por ela. `None`: nada pede revisão (só no horário).
async fn run(ctx: &Arc<Ctx>, trigger: &str) -> Result<Option<String>> {
    let auto = load(ctx);
    let mut items = candidates(ctx).await?;
    items.truncate(auto.per_run as usize);
    if items.is_empty() {
        if trigger == "manual" {
            bail!("Nada para revisar: nenhuma skill ou agent com sinal de problema desde a última revisão");
        }
        return Ok(None);
    }
    if !ctx.installed().await?.contains(&auto.provider) {
        bail!("A IA escolhida não está instalada (tela Conexões)");
    }
    // Presa até a tarefa estar registrada: é a trava contra duas revisões ao mesmo tempo.
    let mut reviewing = locked(&ctx.reviewing);
    if reviewing.as_ref().is_some_and(|task| !task.is_finished()) {
        bail!("A revisão automática já está rodando");
    }
    let id = new_id();
    let entry = new_run(ctx, id.clone(), trigger, auto.provider);
    edit(ctx, |a| {
        a.runs.insert(0, entry);
        Ok(())
    })?;
    let task = ctx.hub.spawn(review_all(ctx.clone(), id.clone(), items, auto.provider, auto.model));
    *reviewing = Some(task.abort_handle());
    Ok(Some(id))
}

fn new_run(ctx: &Ctx, id: String, trigger: &str, provider: Provider) -> AutoRun {
    let (trigger, at) = (trigger.into(), ctx.now());
    AutoRun { id, at, trigger, provider, status: RunStatus::Running, ..Default::default() }
}

fn update_run(ctx: &Ctx, id: &str, change: impl FnOnce(&mut AutoRun)) {
    let done = edit(ctx, |auto| {
        if let Some(run) = auto.runs.iter_mut().find(|r| r.id == id) {
            change(run);
        }
        Ok(())
    });
    if let Err(e) = done {
        eprintln!("Não deu para gravar a revisão: {e:#}");
    }
}

async fn review_all(ctx: Arc<Ctx>, id: String, items: Vec<Candidate>, provider: Provider, model: String) {
    let mut failed = None;
    for item in items {
        match review(&ctx, &item, provider, &model).await {
            Ok(done) => update_run(&ctx, &id, |run| {
                run.reviewed += 1;
                run.proposed += u32::from(done.proposed);
                run.items.push(done);
            }),
            Err(e) => {
                failed = Some(redact(&format!("{e:#}")).chars().take(400).collect::<String>());
                break;
            }
        }
    }
    let now = ctx.now();
    update_run(&ctx, &id, |run| {
        run.status = if failed.is_some() { RunStatus::Error } else { RunStatus::Ok };
        run.error = failed.unwrap_or_default();
        run.ended_at = Some(now);
    });
    ctx.wake.notify_one();
}

async fn proposed_at(ctx: &Ctx, target: &Target) -> Result<Option<i64>> {
    Ok(match target {
        Target::Skill { name } => {
            let skills = ctx.hub.ask(Skills).await?.skills;
            let skill = skills.into_iter().find(|s| s.name == *name).context("Skill não encontrada")?;
            skill.proposal.and_then(|p| p["at"].as_i64())
        }
        Target::Agent { id } => ctx.agent(id).await?.proposal.map(|p| p.meta.at),
    })
}

async fn review(ctx: &Ctx, item: &Candidate, provider: Provider, model: &str) -> Result<ReviewItem> {
    let before = proposed_at(ctx, &item.target).await?;
    let project = match &item.target {
        Target::Agent { id } => ctx.agent(id).await?.project_id,
        Target::Skill { .. } => None,
    };
    let mut extra = Extra::new();
    extra.insert("refine".into(), serde_json::to_value(&item.target)?);
    for (key, value) in [("refineRun", true), ("hidden", true), ("skills", false)] {
        extra.insert(key.into(), value.into());
    }
    let chat = ctx
        .hub
        .ask(CreateChat {
            provider,
            model: model.into(),
            mode: Mode::Read,
            project_id: project,
            title: format!("Revisão automática · {}", item.label),
            forget: true,
            extra,
            ..Default::default()
        })
        .await?;
    // O contexto do alvo vai pelo `RefineBrief` do chat; o pedido é só a regra de quem revisa sozinho.
    let answer = ask(ctx, &chat.id).await;
    if let Err(e) = ctx.hub.ask(DeleteChat(chat.id)).await {
        eprintln!("O chat da revisão ficou: {e:#}");
    }
    answer?;
    let proposed = proposed_at(ctx, &item.target).await?.is_some_and(|at| Some(at) != before);
    let kind = match &item.target {
        Target::Skill { name } => {
            ctx.hub.ask(MarkSkillReviewed(name.clone())).await?;
            "skill"
        }
        Target::Agent { id } => {
            ctx.hub.ask(MarkAgentReviewed(id.clone())).await?;
            "agent"
        }
    };
    Ok(ReviewItem { kind: kind.into(), name: item.label.clone(), proposed })
}

async fn ask(ctx: &Ctx, chat: &str) -> Result<()> {
    let mut reply = pin!(ctx.hub.ask(AskChat { chat: chat.into(), text: AUTO.into() }));
    let Ok(reply) = tokio::time::timeout(TURN, &mut reply).await else {
        ctx.hub.ask(StopChat(chat.into())).await?;
        // Espera o turno fechar para o chat poder ser apagado.
        let _ = tokio::time::timeout(MIN_SLEEP * 30, reply).await;
        bail!("A IA demorou demais para responder.");
    };
    let reply = reply?;
    if reply.status != TurnStatus::Done {
        bail!(reply.error.clone().unwrap_or_else(|| "A IA parou antes de responder.".into()));
    }
    Ok(())
}

async fn start_due(ctx: &Arc<Ctx>) -> Result<()> {
    let now = ctx.now();
    let auto = load(ctx);
    let busy = locked(&ctx.reviewing).as_ref().is_some_and(|task| !task.is_finished());
    if busy || !auto.enabled || auto.next_run_at.is_none_or(|at| at > now) {
        return Ok(());
    }
    edit(ctx, |a| {
        reschedule(a, now);
        Ok(())
    })?;
    let Err(e) = run(ctx, "schedule").await else { return Ok(()) };
    let failed = AutoRun {
        status: RunStatus::Error,
        ended_at: Some(now),
        error: format!("{e:#}"),
        ..new_run(ctx, new_id(), "schedule", auto.provider)
    };
    edit(ctx, |a| {
        a.runs.insert(0, failed);
        Ok(())
    })
}

/// Dorme até o próximo horário, ou até algo mudar.
pub async fn clock(ctx: Arc<Ctx>) {
    loop {
        if let Err(e) = start_due(&ctx).await {
            eprintln!("Relógio do refino: {e:#}");
        }
        let auto = load(&ctx);
        let wait = auto.next_run_at.filter(|_| auto.enabled).map(|at| {
            let left = Duration::from_millis(u64::try_from(at - ctx.now()).unwrap_or(0));
            // Um horário vencido com outra revisão rodando espera ela acabar.
            if left.is_zero() { MAX_SLEEP } else { left.clamp(MIN_SLEEP, MAX_SLEEP) }
        });
        match wait {
            Some(wait) => tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = ctx.wake.notified() => {}
            },
            None => ctx.wake.notified().await,
        }
    }
}
