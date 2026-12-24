//! O que a pessoa muda num lugar: instalar, atualizar, remover, rodar e esquecer.

use anyhow::{Context, Result, bail};
use vesta_contract::{agents::*, now, places::*};

use crate::{Ctx, connect, pc, sync};

/// O agent, o lugar (o primeiro em que está, quando não se diz) e o estado dele lá.
async fn find(ctx: &Ctx, agent: &str, place: Option<String>) -> Result<(Agent, String, AgentPlace)> {
    let agent = ctx.hub.ask(Agents).await?.into_iter().find(|a| a.id == agent);
    let agent = agent.context("Agent não encontrado")?;
    let place = place.or_else(|| agent.places.keys().next().cloned()).unwrap_or_else(|| HERE.into());
    let Some(state) = sync::installed(&agent, &place) else {
        let at = if place == HERE { "neste PC".into() } else { format!("em {}", ctx.vps(&place)?.name) };
        bail!("Este agent não está instalado {at}");
    };
    Ok((agent, place, state))
}

/// Traz as execuções antes de mexer, para nada do que foi feito lá se perder. Quem chama já tem a vez do lugar.
async fn read(ctx: &Ctx, place: &str) {
    if place == HERE { sync::pc_now(ctx).await } else { sync::vps(ctx, place).await }
}

/// Numa VPS a lista guardada só muda quando é lida de novo.
async fn read_vps(ctx: &Ctx, place: &str) {
    if place != HERE {
        sync::vps(ctx, place).await;
    }
}

pub async fn install(
    ctx: &Ctx,
    InstallAgents { place, agents }: InstallAgents,
) -> Result<Vec<(String, Option<String>)>> {
    if agents.is_empty() {
        bail!("Escolha ao menos um agent");
    }
    let turn = ctx.turn_of(&place);
    let _turn = turn.lock().await;
    sync::prepare(ctx, &place).await?;
    let all = ctx.hub.ask(Agents).await?;
    let mut results = Vec::new();
    for id in agents {
        let found = all.iter().find(|a| a.id == id).context("Agent não encontrado");
        let done = match found {
            Ok(agent) => sync::install_one(ctx, &place, agent).await,
            Err(e) => Err(e),
        };
        results.push((id, done.err().map(|e| e.to_string())));
    }
    read_vps(ctx, &place).await;
    ctx.changed();
    Ok(results)
}

pub async fn update(ctx: &Ctx, UpdateInstall { agent, place }: UpdateInstall) -> Result<()> {
    let (agent, place, _) = find(ctx, &agent, place).await?;
    let turn = ctx.turn_of(&place);
    let _turn = turn.lock().await;
    sync::prepare(ctx, &place).await?;
    read(ctx, &place).await;
    // A leitura pode ter mudado as lições dele.
    let (agent, place, _) = find(ctx, &agent.id, Some(place)).await?;
    sync::install_one(ctx, &place, &agent).await?;
    read_vps(ctx, &place).await;
    ctx.changed();
    Ok(())
}

async fn take_out(ctx: &Ctx, place: &str, slug: &str) -> Result<()> {
    if place == HERE {
        return ctx.pc.remove(slug).await;
    }
    let remote = ctx.remote(&ctx.vps(place)?)?;
    ctx.heard(place, remote.remove(slug).await)
}

pub async fn remove(ctx: &Ctx, RemoveInstall { agent, place }: RemoveInstall) -> Result<()> {
    let (agent, place, state) = find(ctx, &agent, place).await?;
    let turn = ctx.turn_of(&place);
    let _turn = turn.lock().await;
    read(ctx, &place).await;
    take_out(ctx, &place, &state.slug).await?;
    sync::set(ctx, &agent.id, &place, None).await?;
    read_vps(ctx, &place).await;
    ctx.changed();
    Ok(())
}

pub async fn run_now(ctx: &Ctx, RunAtPlace { agent, place }: RunAtPlace) -> Result<()> {
    let (agent, place, _) = find(ctx, &agent, place).await?;
    let turn = ctx.turn_of(&place);
    let _turn = turn.lock().await;
    let (_, _, mut state) = find(ctx, &agent.id, Some(place.clone())).await?;
    let known = match place.as_str() {
        HERE => sync::list(ctx, HERE).await?,
        id => ctx.vps(id)?.snapshot.map(|s| s.list).unwrap_or_default(),
    };
    if sync::listed(&known).iter().any(|x| x.slug == state.slug && x.running.is_some()) {
        bail!("Este agent já está rodando");
    }
    sync::prepare(ctx, &place).await?;
    if place == HERE {
        pc::start(ctx, &state.slug)?;
    } else {
        let remote = ctx.remote(&ctx.vps(&place)?)?;
        ctx.heard(&place, remote.start(&state.slug).await)?;
    }
    state.running = Some(now());
    sync::set(ctx, &agent.id, &place, Some(state)).await?;
    ctx.changed();
    Ok(())
}

pub async fn runs(ctx: &Ctx, PlaceRuns { agent, place }: PlaceRuns) -> Result<Vec<PlaceRun>> {
    let (_, place, state) = find(ctx, &agent, place).await?;
    sync::runs(ctx, &place, &state.slug, 30).await
}

/// Neste PC o executor é o próprio VeSTA; numa VPS, os arquivos vão de novo.
pub async fn update_runner(ctx: &Ctx, place: &str) -> Result<()> {
    if place == HERE {
        return pc::prepare(ctx).await;
    }
    let turn = ctx.turn_of(place);
    let _turn = turn.lock().await;
    let saved = ctx.vps(place)?;
    let remote = ctx.remote(&saved)?;
    let written = async {
        let runner = remote.write_runner(env!("CARGO_PKG_VERSION")).await?;
        remote.configure(&saved.ais, &saved.scheduler, &saved.path).await?;
        anyhow::Ok(runner)
    };
    let runner = ctx.heard(place, written.await)?;
    ctx.edit(place, |p| p.runner = Some(runner))?;
    ctx.changed();
    Ok(())
}

/// Mesmo com o "vai sozinho" desligado.
pub async fn update_all(ctx: &Ctx, place: Option<String>) -> Result<(usize, usize)> {
    let places = match place {
        Some(place) => vec![place],
        None => std::iter::once(HERE.to_owned()).chain(ctx.all()?.into_iter().map(|p| p.id)).collect(),
    };
    let (mut updated, mut failed) = (0, 0);
    for place in places {
        let turn = ctx.turn_of(&place);
        let _turn = turn.lock().await;
        // Ler antes: uma mudança de agora há pouco só é marcada por uma leitura.
        read(ctx, &place).await;
        let before = sync::stale(ctx, &place).await?.len();
        if before == 0 {
            continue;
        }
        if let Err(e) = sync::carry(ctx, &place, true).await {
            eprintln!("Onde rodam, {place}: {e:#}");
        }
        read(ctx, &place).await;
        let left = sync::stale(ctx, &place).await?.len();
        updated += before.saturating_sub(left);
        failed += left;
    }
    ctx.changed();
    Ok((updated, failed))
}

/// Ler de novo agora; numa VPS, as IAs também (instalaram uma desde a conexão?).
pub async fn refresh(ctx: &Ctx, place: &str) -> Result<()> {
    let turn = ctx.turn_of(place);
    let _turn = turn.lock().await;
    if place != HERE {
        let remote = ctx.remote(&ctx.vps(place)?)?;
        let info = ctx.heard(place, connect::probe(&remote).await)?;
        ctx.edit(place, |p| {
            (p.ais, p.kind, p.os, p.linger, p.path) = (info.ais, info.kind, info.os, info.linger, info.path);
        })?;
        let saved = ctx.vps(place)?;
        if saved.runner.is_some() {
            ctx.heard(place, remote.configure(&saved.ais, &saved.scheduler, &saved.path).await)?;
        }
    }
    read(ctx, place).await;
    Ok(())
}

/// Os agents saem da VPS antes (as execuções vão para o diário); os que não saem ficam lá e são contados. A pasta do
/// executor fica: apagar é com a pessoa (`rm -rf ~/.vesta-agents`).
pub async fn forget(ctx: &Ctx, place: &str) -> Result<usize> {
    let turn = ctx.turn_of(place);
    let _turn = turn.lock().await;
    ctx.vps(place)?;
    if !sync::agents_at(ctx, place).await?.is_empty() {
        sync::vps(ctx, place).await;
    }
    let mut left = 0;
    for (agent, state) in sync::agents_at(ctx, place).await? {
        if take_out(ctx, place, &state.slug).await.is_err() {
            left += 1;
        }
        sync::set(ctx, &agent.id, place, None).await?;
    }
    ctx.delete(place)?;
    ctx.changed();
    Ok(left)
}
