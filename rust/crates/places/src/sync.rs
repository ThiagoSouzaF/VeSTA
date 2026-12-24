//! Ler os lugares: cada execução que terminou lá entra no diário, e o que mudou no VeSTA vai para lá sozinho.

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use vesta_contract::{agents::*, ai::Connections, now, places::*};

use crate::{
    Ctx, package, pc,
    saved::{Place, Snapshot},
    ssh::Offline,
};

/// Uma VPS é lida a cada poucos minutos; a cada passada enquanto um agent dela roda.
const VPS_EVERY: i64 = 3 * 60_000;
const VPS_BUSY: i64 = 19_000;

/// O que o lugar tem instalado, da pasta deste PC ou de uma VPS.
pub async fn list(ctx: &Ctx, place: &str) -> Result<Vec<Value>> {
    if place == HERE {
        return Ok(ctx.pc.list().iter().map(serde_json::to_value).collect::<Result<_, _>>()?);
    }
    let remote = ctx.remote(&ctx.vps(place)?)?;
    ctx.heard(place, remote.list().await)
}

pub async fn runs(ctx: &Ctx, place: &str, slug: &str, n: usize) -> Result<Vec<PlaceRun>> {
    if place == HERE {
        let runs = ctx.pc.runs(slug, n)?;
        return Ok(serde_json::from_value(serde_json::to_value(runs)?)?);
    }
    let remote = ctx.remote(&ctx.vps(place)?)?;
    ctx.heard(place, remote.runs(slug, n).await)
}

pub async fn prepare(ctx: &Ctx, place: &str) -> Result<()> {
    if place == HERE { pc::prepare(ctx).await } else { Ok(()) }
}

pub fn listed(list: &[Value]) -> Vec<PlaceAgent> {
    list.iter().filter_map(|item| serde_json::from_value(item.clone()).ok()).collect()
}

pub fn installed(agent: &Agent, place: &str) -> Option<AgentPlace> {
    agent.places.get(place).map(|v| serde_json::from_value(v.clone()).unwrap_or_default())
}

pub async fn set(ctx: &Ctx, agent: &str, place: &str, install: Option<AgentPlace>) -> Result<()> {
    let install = install.map(|i| json!(i));
    ctx.hub.ask(SetAgentPlace { agent: agent.into(), place: place.into(), install }).await
}

/// Os agents instalados num lugar, com o estado de cada um lá.
pub async fn agents_at(ctx: &Ctx, place: &str) -> Result<Vec<(Agent, AgentPlace)>> {
    let agents = ctx.hub.ask(Agents).await?;
    Ok(agents.into_iter().filter_map(|a| installed(&a, place).map(|p| (a, p))).collect())
}

/// Traz o que o lugar fez e acompanha o "rodando" e o "antigo". Um agent apagado à mão lá deixa de estar instalado.
async fn absorb(ctx: &Ctx, place: &str, list: &[Value]) -> Result<bool> {
    let list = listed(list);
    let mut changed = false;
    for (agent, before) in agents_at(ctx, place).await? {
        let Some(there) = list.iter().find(|x| x.vesta_id == agent.id) else {
            set(ctx, &agent.id, place, None).await?;
            changed = true;
            continue;
        };
        let mut state = before.clone();
        // Logo depois do "Rodar agora" o executor ainda está subindo: o clique vale como rodando por até um minuto,
        // até aparecer uma execução começada depois dele.
        let since = before
            .running
            .filter(|at| there.last.as_ref().is_none_or(|l| l.at < at - 2000) && now() - at < 60_000);
        state.running = there.running.map(|r| r.at).or(since);
        state.outdated = package::of(ctx, &agent, place).await?.hash != there.hash;
        if state != before {
            set(ctx, &agent.id, place, Some(state)).await?;
            changed = true;
        }
        let new = there.last.as_ref().is_some_and(|l| !agent.runs.iter().any(|r| r.id == l.id));
        if new {
            for run in runs(ctx, place, &there.slug, 10).await?.into_iter().rev() {
                if !agent.runs.iter().any(|r| r.id == run.id) {
                    ctx.hub.ask(ImportPlaceRun { agent: agent.id.clone(), place: place.into(), run }).await?;
                    changed = true;
                }
            }
        }
    }
    Ok(changed)
}

pub async fn has_ai(ctx: &Ctx, place: &str, agent: &Agent) -> Result<bool> {
    Ok(if place == HERE {
        let found = ctx.hub.ask(Connections::default()).await?;
        found.iter().any(|c| c.provider == agent.provider && c.exe.is_some())
    } else {
        ctx.vps(place)?.ais.contains_key(agent.provider.id())
    })
}

pub async fn install_one(ctx: &Ctx, place: &str, agent: &Agent) -> Result<()> {
    if !has_ai(ctx, place, agent).await? {
        let at = if place == HERE { "neste PC".into() } else { format!("em {}", ctx.vps(place)?.name) };
        bail!("A IA de \"{}\" não está instalada {at}", agent.name);
    }
    let package = package::of(ctx, agent, place).await?;
    let reply = if place == HERE {
        serde_json::to_value(ctx.pc.install(package).await?)?
    } else {
        let remote = ctx.remote(&ctx.vps(place)?)?;
        ctx.heard(place, remote.install(&serde_json::to_value(package)?).await)?
    };
    let text = |key: &str| reply.get(key).and_then(Value::as_str).map(str::to_owned);
    let state = AgentPlace {
        slug: text("slug").context("O lugar não disse onde instalou")?,
        hash: text("hash").unwrap_or_default(),
        at: now(),
        task: text("task"),
        running: installed(agent, place).and_then(|p| p.running),
        ..Default::default()
    };
    set(ctx, &agent.id, place, Some(state)).await
}

/// Antigo: marcado na última leitura, ou mudado no VeSTA desde a instalação.
pub async fn stale(ctx: &Ctx, place: &str) -> Result<Vec<(Agent, AgentPlace)>> {
    let mut stale = Vec::new();
    for (agent, state) in agents_at(ctx, place).await? {
        if state.outdated || package::of(ctx, &agent, place).await?.hash != state.hash {
            stale.push((agent, state));
        }
    }
    Ok(stale)
}

/// Reinstala o que ficou antigo, menos o que está rodando. Um que não vai guarda o motivo e o antigo continua.
pub async fn carry(ctx: &Ctx, place: &str, force: bool) -> Result<bool> {
    if !force && !ctx.auto()? {
        return Ok(false);
    }
    let mut due = stale(ctx, place).await?;
    due.retain(|(_, state)| state.running.is_none());
    if due.is_empty() {
        return Ok(false);
    }
    prepare(ctx, place).await?;
    for (agent, mut state) in due {
        if let Err(e) = install_one(ctx, place, &agent).await {
            if e.to_string().starts_with(OFFLINE) || e.is::<Offline>() {
                return Err(e);
            }
            state.auto_error = Some(e.to_string());
            set(ctx, &agent.id, place, Some(state)).await?;
        }
    }
    Ok(true)
}

/// Este PC, lido na hora.
pub async fn pc(ctx: &Ctx) {
    let turn = ctx.turn_of(HERE);
    let _turn = turn.lock().await;
    pc_now(ctx).await;
}

/// Quem chama já tem a vez deste PC.
pub async fn pc_now(ctx: &Ctx) {
    let read = async {
        if agents_at(ctx, HERE).await?.is_empty() {
            return anyhow::Ok(());
        }
        let found = list(ctx, HERE).await?;
        let absorbed = absorb(ctx, HERE, &found).await?;
        if carry(ctx, HERE, false).await? || absorbed {
            ctx.changed();
        }
        Ok(())
    };
    if let Err(e) = read.await {
        eprintln!("Onde rodam, este PC: {e:#}");
    }
}

/// Uma VPS: a lista (guardada) e as execuções que o diário não tem. Quem chama já tem a vez dela. Falhar não é erro:
/// o lugar fica marcado fora do ar.
pub async fn vps(ctx: &Ctx, id: &str) {
    let read = async {
        let found = list(ctx, id).await?;
        keep(ctx, id, found.clone())?;
        absorb(ctx, id, &found).await?;
        if carry(ctx, id, false).await? {
            keep(ctx, id, list(ctx, id).await?)?;
        }
        anyhow::Ok(())
    };
    match read.await {
        Ok(()) => ctx.changed(),
        Err(e) => eprintln!("Onde rodam, {id}: {e:#}"),
    }
}

fn keep(ctx: &Ctx, id: &str, list: Vec<Value>) -> Result<()> {
    ctx.edit(id, |p| p.snapshot = Some(Snapshot { list, at: now() }))
}

async fn is_due(ctx: &Ctx, place: &Place) -> Result<bool> {
    let busy = agents_at(ctx, &place.id).await?.iter().any(|(_, s)| s.running.is_some());
    let read = place.snapshot.as_ref().map_or(0, |s| s.at);
    Ok(now() - read >= if busy { VPS_BUSY } else { VPS_EVERY })
}

/// Manda ler as VPS que passaram do tempo, sem esperar por elas.
pub fn due(ctx: &Arc<Ctx>) -> Result<()> {
    for place in ctx.all()? {
        let ctx = ctx.clone();
        ctx.hub.clone().spawn(async move {
            let turn = ctx.turn_of(&place.id);
            // Já sendo lida: não se enfileira outra.
            let Ok(_turn) = turn.try_lock() else { return };
            if is_due(&ctx, &place).await.unwrap_or(false) {
                vps(&ctx, &place.id).await;
            }
        });
    }
    Ok(())
}
