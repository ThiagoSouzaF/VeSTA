//! O que a pessoa faz com uma equipe: criar, mudar, apagar, responder e juntar o trabalho.

use std::{collections::BTreeMap, path::Path};

use anyhow::{Context, Result, bail};
use vesta_contract::{Event, event::Domain, new_id, now, project::Projects, teams::*};

use crate::{Ctx, KIND, git, note, post, run::project_of, scenes};

const BUSY: &str = "Espere os agents terminarem o turno (ou pare todos) antes de mudar a equipe";

pub async fn save(ctx: &Ctx, SaveTeam { id, input }: SaveTeam) -> Result<Team> {
    let projects = ctx.hub.ask(Projects).await?;
    let known = projects.iter().any(|p| p.id == input.project_id);
    if !known {
        bail!("Projeto não encontrado");
    }
    if let Some(id) = id {
        let _git = ctx.git.lock().await;
        let mut before = Team::default();
        let team = ctx.change(&id, |t| {
            if t.busy() {
                bail!(BUSY);
            }
            before = t.clone();
            t.apply(input)?;
            t.updated_at = now();
            Ok(())
        })?;
        before.members.retain(|m| team.member(&m.id).is_none());
        return if before.members.is_empty() { Ok(team) } else { farewell(ctx, before).await };
    }
    let mut team = Team { id: new_id(), created_at: now(), updated_at: now(), ..Default::default() };
    team.apply(input)?;
    let _disk = ctx.lock();
    ctx.save(&team)?;
    Ok(team)
}

/// As pastas de quem saiu (os únicos membros em `gone`) são apagadas, menos a que tem trabalho sem commit.
async fn farewell(ctx: &Ctx, gone: Team) -> Result<Team> {
    let mut kept = Vec::new();
    if let Some(project) = project_of(ctx, &gone).await? {
        for (m, dir) in own_folders(ctx, &gone) {
            if git::retire_worktree(Path::new(&project.path), dir).await.is_err() {
                kept.push(format!("A pasta de {} ficou, com mudanças sem commit: {}", m.name, dir.display()));
            }
        }
    }
    ctx.change(&gone.id, |t| {
        kept.iter().for_each(|text| note(t, None, text));
        Ok(())
    })
}

/// As cópias de trabalho feitas aqui. As de uma equipe importada são do VeSTA antigo e ficam.
fn own_folders<'a>(ctx: &'a Ctx, team: &'a Team) -> impl Iterator<Item = (&'a Member, &'a Path)> {
    let own = |m: &'a Member| Some((m, Path::new(m.workdir.as_deref().filter(|_| m.branch.is_some())?)));
    team.members.iter().filter_map(own).filter(|(_, dir)| dir.starts_with(&ctx.worktrees))
}

pub fn place(ctx: &Ctx, PlaceTeamCards { team, positions }: PlaceTeamCards) -> Result<Team> {
    let inside = |p: &Point| Point { x: p.x.clamp(0.05, 0.95), y: p.y.clamp(0.05, 0.95) };
    ctx.change(&team, |t| {
        for (id, point) in positions.iter().filter(|(_, p)| p.x.is_finite() && p.y.is_finite()) {
            let point = inside(point);
            if id == HUMAN {
                t.you = Some(point);
            } else if let Some(m) = t.member_mut(id) {
                (m.x, m.y) = (Some(point.x), Some(point.y));
            }
        }
        Ok(())
    })
}

/// A equipe some; os chats voltam para Conversas e as pastas dos agents somem (as branches ficam no projeto).
pub async fn delete(ctx: &Ctx, id: &str) -> Result<()> {
    let _git = ctx.git.lock().await;
    let team = {
        let _disk = ctx.lock();
        let team = ctx.load(id)?;
        if team.busy() {
            bail!("Pare a equipe antes de apagar");
        }
        ctx.store.delete_doc(KIND, id)?;
        team
    };
    for mut chat in ctx.store.chats()? {
        if chat.extra.get("teamId").and_then(|v| v.as_str()) == Some(id) {
            for key in ["teamId", "memberId", "workdir"] {
                chat.extra.remove(key);
            }
            ctx.store.save_chat(&chat)?;
            ctx.hub.emit(Event::ChatChanged(chat));
        }
    }
    ctx.hub.emit(Event::Changed(Domain::Teams));
    scenes::remove(ctx, id)?;
    let Some(project) = project_of(ctx, &team).await? else { return Ok(()) };
    for (m, dir) in own_folders(ctx, &team) {
        if let Err(e) = git::remove_worktree(Path::new(&project.path), dir).await {
            eprintln!("Não deu para apagar a pasta de {}: {e:#}", m.name);
        }
    }
    Ok(())
}

fn written(text: &str, what: &str) -> Result<String> {
    let text: String = text.trim().chars().take(crate::MAX_MESSAGE).collect();
    if text.is_empty() {
        bail!("{what}");
    }
    Ok(text)
}

/// A resposta da pessoa a uma pergunta: quem perguntou acorda com ela.
pub fn answer(ctx: &Ctx, AnswerAsk { team, ask, text, decision }: AnswerAsk) -> Result<Team> {
    ctx.change(&team, |t| {
        let found = t.asks.iter_mut().find(|a| a.id == ask && a.status == AskStatus::Open);
        let found = found.context("Essa pergunta já foi respondida")?;
        let reply = written(&text, "Escreva a resposta")?;
        found.status = AskStatus::Answered;
        found.answer = Some(reply.clone());
        found.answered_at = Some(now());
        found.decision = decision;
        let from = found.from.clone();
        post(t, Some(HUMAN), Some(&from), MessageKind::Answer, &reply);
        Ok(())
    })
}

pub fn say(ctx: &Ctx, SayToMember { team, member, text }: SayToMember) -> Result<Team> {
    ctx.change(&team, |t| {
        t.member(&member).context("Agent não encontrado")?;
        let body = written(&text, "Escreva a mensagem")?;
        post(t, Some(HUMAN), Some(&member), MessageKind::Task, &body);
        Ok(())
    })
}

pub async fn merge(ctx: &Ctx, MergeBranch { team, member }: MergeBranch) -> Result<Merged> {
    let _git = ctx.git.lock().await;
    let found = ctx.load(&team)?;
    let project = project_of(ctx, &found).await?;
    let own = found.member(&member).and_then(|m| Some((m.branch.clone()?, m.workdir.clone()?)));
    let (Some((branch, workdir)), Some(project)) = (own, project) else {
        bail!("Este agent não tem uma branch própria");
    };
    let merged = git::merge(Path::new(&project.path), Path::new(&workdir), &branch).await?;
    ctx.change(&team, |t| {
        note(t, Some(HUMAN), &format!("Você juntou {branch} em {}.", merged.into));
        Ok(())
    })?;
    Ok(merged)
}

pub async fn branches(ctx: &Ctx, id: &str) -> Result<BTreeMap<String, u32>> {
    let team = ctx.load(id)?;
    let mut ahead = BTreeMap::new();
    let Some(project) = project_of(ctx, &team).await? else { return Ok(ahead) };
    for m in &team.members {
        if let Some(branch) = &m.branch {
            ahead.insert(m.id.clone(), git::ahead(Path::new(&project.path), branch).await);
        }
    }
    Ok(ahead)
}
