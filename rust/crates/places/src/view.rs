//! O que a tela mostra de cada lugar.

use anyhow::Result;
use vesta_contract::{
    agents::{Agent, Agents, ScheduleKind, next_run},
    ai::{Connections, Provider},
    now,
    places::*,
};

use crate::{Ctx, package, runner_files, saved::Place, sync};

async fn agents(ctx: &Ctx, all: &[Agent], place: &str, list: Vec<PlaceAgent>) -> Result<Vec<PlaceAgentView>> {
    let mut views = Vec::new();
    for listed in list {
        let agent = all.iter().find(|a| a.id == listed.vesta_id);
        let outdated = match agent {
            Some(a) => package::of(ctx, a, place).await?.hash != listed.hash,
            None => false,
        };
        let next = agent
            .filter(|a| a.schedule.kind != ScheduleKind::Manual)
            .and_then(|a| next_run(&a.schedule, now()));
        views.push(PlaceAgentView { agent: agent.map(|a| a.id.clone()), listed, outdated, next });
    }
    Ok(views)
}

async fn here(ctx: &Ctx, all: &[Agent]) -> Result<PlaceView> {
    let status = ctx.pc.status();
    let scheduler = status["scheduler"].as_str().unwrap_or("none").to_owned();
    let windows = scheduler == "windows";
    let home = ctx.pc.home.to_string_lossy().into_owned();
    let found = ctx.hub.ask(Connections::default()).await?;
    let ais = Provider::ALL
        .iter()
        .map(|&provider| PlaceAi {
            provider,
            installed: found.iter().any(|c| c.provider == provider && c.exe.is_some()),
            note: String::new(),
        })
        .collect();
    let mut commands = vec![format!("\"{}\" --vesta-agent list --home \"{home}\"", ctx.launcher.0.display())];
    if windows {
        commands.push("schtasks /query /tn \"\\VeSTA\\\"".into());
    }
    commands.push(format!("explorer \"{home}\""));
    let kind = match windows {
        true => "Windows · Agendador de Tarefas",
        false => "Sem agendador · só quando você pedir",
    };
    let list = sync::listed(&sync::list(ctx, HERE).await?);
    Ok(PlaceView {
        id: HERE.into(),
        name: "Este PC".into(),
        kind: kind.into(),
        scheduler,
        home,
        online: true,
        auto: ctx.auto()?,
        ais,
        commands,
        agents: agents(ctx, all, HERE, list).await?,
        ..Default::default()
    })
}

async fn vps(ctx: &Ctx, all: &[Agent], place: Place) -> Result<PlaceView> {
    let target = place.target().ok();
    let ais = Provider::ALL
        .iter()
        .map(|&provider| PlaceAi {
            provider,
            installed: place.ais.contains_key(provider.id()),
            note: match provider {
                Provider::Drael => "só no Windows por enquanto".into(),
                _ => String::new(),
            },
        })
        .collect();
    let mut commands: Vec<String> = target.iter().map(Target::ssh_line).collect();
    commands.push(format!("{}/runner/vesta-agent list", place.home));
    if place.scheduler == "systemd" {
        commands.push("systemctl --user list-timers 'vesta-agent-*'".into());
        commands.push("journalctl --user -u 'vesta-agent-*' -n 50".into());
    }
    let snapshot = place.snapshot.clone().unwrap_or_default();
    let list = sync::listed(&snapshot.list);
    Ok(PlaceView {
        agents: agents(ctx, all, &place.id, list).await?,
        online: place.is_online(),
        runner_outdated: place.runner.as_ref().is_some_and(|r| r.hash != runner_files::hash()),
        read_at: place.snapshot.is_some().then_some(snapshot.at),
        auto: ctx.auto()?,
        id: place.id,
        name: place.name,
        kind: place.kind,
        scheduler: place.scheduler,
        home: place.home,
        target,
        linger: place.linger,
        seen: place.seen,
        error: place.error,
        runner: place.runner,
        ais,
        commands,
    })
}

pub async fn all(ctx: &Ctx) -> Result<Vec<PlaceView>> {
    let agents = ctx.hub.ask(Agents).await?;
    let mut views = vec![here(ctx, &agents).await?];
    for place in ctx.all()? {
        views.push(vps(ctx, &agents, place).await?);
    }
    Ok(views)
}

pub fn briefs(ctx: &Ctx) -> Result<Vec<PlaceBrief>> {
    Ok(ctx
        .all()?
        .into_iter()
        .map(|p| PlaceBrief {
            online: p.is_online(),
            runner_ready: p.runner.as_ref().is_some_and(|r| r.hash == runner_files::hash()),
            ais: Provider::ALL.into_iter().filter(|a| p.ais.contains_key(a.id())).collect(),
            id: p.id,
            name: p.name,
        })
        .collect())
}
