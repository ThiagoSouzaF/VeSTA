//! O revezamento: quem acorda, o turno de cada um no próprio chat e os limites que param a equipe.

use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use anyhow::{Result, bail};
use vesta_contract::{
    ai::Connections,
    chat::*,
    now,
    project::{Project, Projects},
    teams::*,
};

use crate::{Ctx, note, post, prompt, remote, short, stamp, worktrees};

const MAX_TITLE: usize = 100;
const REMOTE_EVERY: Duration = Duration::from_secs(15);

/// Ao abrir: ninguém está mais no meio de um turno, e a equipe que trabalhava espera a pessoa continuar.
pub fn recover(ctx: &Ctx) -> Result<()> {
    for mut team in ctx.all()? {
        let before = team.clone();
        // Um turno numa VPS continua lá; só a pessoa o descarta, parando a equipe.
        team.members.iter_mut().filter(|m| m.job.is_none()).for_each(|m| m.busy = false);
        if team.status == TeamStatus::Running {
            team.status = TeamStatus::Paused;
            note(&mut team, None, "O VeSTA fechou com a equipe trabalhando. Continue quando quiser.");
        }
        if team != before {
            ctx.save(&team)?;
        }
    }
    Ok(())
}

/// Confere o revezamento sempre que uma equipe muda.
pub async fn schedule(ctx: Arc<Ctx>) {
    loop {
        // Um turno numa VPS não avisa quando termina, nem um lugar quando volta: de tempos em tempos, confere.
        let waits = ctx.all().unwrap_or_default().iter().any(|t| {
            t.members.iter().any(|m| m.job.is_some() || (m.is_remote() && t.status == TeamStatus::Running))
        });
        tokio::select! {
            _ = ctx.wake.notified() => {}
            _ = tokio::time::sleep(REMOTE_EVERY), if waits => {}
        }
        if let Err(e) = remote::collect(&ctx).await {
            eprintln!("Turnos em VPS: {e:#}");
        }
        if let Err(e) = tick(&ctx).await {
            eprintln!("Revezamento das equipes: {e:#}");
        }
    }
}

async fn tick(ctx: &Arc<Ctx>) -> Result<()> {
    if !ctx.all()?.iter().any(|t| t.status == TeamStatus::Running) {
        return Ok(());
    }
    let projects = ctx.hub.ask(Projects).await?;
    let names: HashMap<_, _> = projects.into_iter().map(|p| (p.id, p.name)).collect();
    let places = remote::places(ctx, &ctx.all()?).await?;
    let _disk = ctx.lock();
    for mut team in ctx.all()?.into_iter().filter(|t| t.status == TeamStatus::Running) {
        let pause = if team.over_budget(now()) {
            Some("A equipe pausou: chegou ao teto de tokens de hoje.".to_owned())
        } else if team.turns >= team.max_turns && !team.busy() {
            let turns = team.max_turns;
            Some(format!("A equipe pausou depois de {turns} turnos. Confira o quadro e continue se quiser."))
        } else {
            None
        };
        if let Some(why) = pause {
            team.status = TeamStatus::Paused;
            note(&mut team, None, &why);
            ctx.save(&team)?;
            continue;
        }
        let (away, held) = remote::hold(&mut team, &places);
        let due = team.due(now(), &away);
        if due.is_empty() {
            if held {
                ctx.save(&team)?;
            }
            continue;
        }
        let mut turns = Vec::new();
        let mut far = Vec::new();
        for id in due {
            // O limite vale também dentro da mesma rodada.
            if team.turns >= team.max_turns {
                break;
            }
            let Some(member) = team.member(&id) else { continue };
            let project = names.get(&team.project_id).map_or("", String::as_str);
            if member.is_remote() {
                far.extend(remote::begin(&mut team, &id, project, &places));
                continue;
            }
            turns.push((id.clone(), prompt::turn(&team, member, project, None)));
            let read = stamp(&team);
            if let Some(m) = team.member_mut(&id) {
                (m.busy, m.read_at, m.turns) = (true, read, m.turns + 1);
            }
            team.turns += 1;
        }
        ctx.save(&team)?;
        for (member, text) in turns {
            ctx.hub.spawn(turn(ctx.clone(), team.id.clone(), member, text));
        }
        for pending in far {
            ctx.hub.spawn(remote::send(ctx.clone(), team.id.clone(), pending));
        }
    }
    Ok(())
}

/// O chat do agent: o mesmo enquanto a IA, a pasta e a memória não mudam (uma sessão pertence a eles).
async fn chat_of(ctx: &Ctx, team: &Team, member: &Member) -> Result<String> {
    let workdir = member.workdir.as_deref().filter(|dir| Path::new(dir).is_dir());
    if let Some(id) = &member.chat_id
        && let Ok(chat) = ctx.hub.ask(GetChat(id.clone())).await
        && chat.provider == member.provider
        && chat.memory == team.memory
        && chat.extra.get("workdir").and_then(|v| v.as_str()) == workdir
    {
        if chat.model != member.model || chat.mode != member.mode {
            let (model, mode) = (Some(member.model.clone()), Some(member.mode));
            ctx.hub.ask(UpdateChat { chat: id.clone(), model, mode, ..Default::default() }).await?;
        }
        return Ok(id.clone());
    }
    let mut request = CreateChat {
        provider: member.provider,
        model: member.model.clone(),
        mode: member.mode,
        project_id: Some(team.project_id.clone()),
        title: format!("{} · {}", team.name, member.name).chars().take(MAX_TITLE).collect(),
        forget: !team.memory,
        ..Default::default()
    };
    request.extra.insert("teamId".into(), team.id.clone().into());
    request.extra.insert("memberId".into(), member.id.clone().into());
    if let Some(dir) = workdir {
        request.extra.insert("workdir".into(), dir.into());
    }
    let id = ctx.hub.ask(request).await?.id;
    ctx.change(&team.id, |t| {
        if let Some(m) = t.member_mut(&member.id) {
            m.chat_id = Some(id.clone());
        }
        Ok(())
    })?;
    Ok(id)
}

/// `None`: a pessoa parou a equipe antes de o turno sair.
async fn ask(ctx: &Ctx, team: &str, member: &str, text: String) -> Result<Option<Arc<Message>>> {
    let snapshot = ctx.load(team)?;
    let Some(m) = snapshot.member(member) else { return Ok(None) };
    let chat = chat_of(ctx, &snapshot, m).await?;
    if ctx.load(team)?.status == TeamStatus::Stopped {
        return Ok(None);
    }
    Ok(Some(ctx.hub.ask(AskChat { chat, text }).await?))
}

async fn turn(ctx: Arc<Ctx>, team: String, member: String, text: String) {
    let reply = ask(&ctx, &team, &member, text).await;
    // Fechando o app, o turno é dado por interrompido na próxima abertura, com o motivo certo.
    if ctx.closing.load(Ordering::SeqCst) {
        return;
    }
    let done = ctx.change(&team, |t| {
        finish(t, &member, reply);
        Ok(())
    });
    if let Err(e) = done {
        eprintln!("Não deu para gravar o fim do turno da equipe: {e:#}");
    }
}

/// Libera o agent e anota o que o turno gastou e disse.
fn finish(team: &mut Team, member: &str, reply: Result<Option<Arc<Message>>>) {
    let today = day_of(now());
    let Some(m) = team.member_mut(member) else { return };
    m.busy = false;
    let name = m.name.clone();
    let problem = match reply {
        Ok(None) => return,
        Ok(Some(reply)) => {
            let used = reply.usage.map_or(0, |u| u.total());
            m.tokens += used;
            let last = reply.text.lines().rev().map(str::trim).find(|l| !l.is_empty());
            m.last_line = last.unwrap_or_default().chars().take(200).collect();
            if team.spent.day != today {
                team.spent = Spent { day: today, tokens: 0 };
            }
            team.spent.tokens += used;
            (reply.status != TurnStatus::Done).then(|| match &reply.error {
                Some(error) => format!("{name} parou no meio do turno: {}", short(error)),
                None => format!("{name} parou no meio do turno."),
            })
        }
        Err(e) => {
            // Sem conseguir começar, insistir só repetiria o erro.
            if team.status == TeamStatus::Running {
                team.status = TeamStatus::Paused;
            }
            Some(format!("{name} não conseguiu começar: {}", short(&format!("{e:#}"))))
        }
    };
    if let Some(problem) = problem {
        note(team, None, &problem);
    }
}

pub async fn project_of(ctx: &Ctx, team: &Team) -> Result<Option<Project>> {
    Ok(ctx.hub.ask(Projects).await?.into_iter().find(|p| p.id == team.project_id))
}

pub async fn start(ctx: &Ctx, id: &str) -> Result<Team> {
    let _git = ctx.git.lock().await;
    let team = ctx.load(id)?;
    if team.status == TeamStatus::Running {
        return Ok(team);
    }
    let names = |list: Vec<&Member>| list.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", ");
    remote::check(&team, &remote::places(ctx, std::slice::from_ref(&team)).await?)?;
    let connections = ctx.hub.ask(Connections::default()).await?;
    let installed = |m: &Member| connections.iter().any(|c| c.provider == m.provider && c.exe.is_some());
    let missing: Vec<&Member> = team.members.iter().filter(|m| !m.is_remote() && !installed(m)).collect();
    if !missing.is_empty() {
        bail!("Instale a IA de {} (tela Conexões) ou troque na equipe", names(missing));
    }
    let Some(project) = project_of(ctx, &team).await? else { bail!("O projeto da equipe não existe mais") };
    worktrees::prepare(ctx, &team, &project).await?;
    ctx.change(id, |t| {
        (t.status, t.turns, t.note) = (TeamStatus::Running, 0, String::new());
        // O objetivo chega ao líder como a primeira tarefa; quem já trabalhou segue do quadro.
        if t.messages.iter().all(|m| m.kind == MessageKind::Note) {
            let lead = t.lead().map(|m| m.id.clone()).unwrap_or_default();
            let goal = format!("Objetivo: {}", t.goal);
            post(t, Some(HUMAN), Some(&lead), MessageKind::Task, &goal);
        } else {
            note(t, Some(HUMAN), "Você retomou a equipe.");
        }
        Ok(())
    })
}

pub fn pause(ctx: &Ctx, id: &str) -> Result<Team> {
    ctx.change(id, |t| {
        if t.status == TeamStatus::Running {
            t.status = TeamStatus::Paused;
            let text = "Você pausou a equipe: quem está trabalhando termina o turno, ninguém novo começa.";
            note(t, Some(HUMAN), text);
        }
        Ok(())
    })
}

pub async fn stop(ctx: &Ctx, id: &str) -> Result<Team> {
    let mut chats = Vec::new();
    let mut jobs = Vec::new();
    let team = ctx.change(id, |t| {
        t.status = TeamStatus::Stopped;
        for m in t.members.iter_mut().filter(|m| m.busy) {
            if let Some(job) = m.job.take() {
                m.busy = false;
                jobs.push(job);
            } else if let Some(chat) = &m.chat_id {
                chats.push(chat.clone());
            }
        }
        note(t, Some(HUMAN), "Você parou todos os agents.");
        Ok(())
    })?;
    for chat in chats {
        ctx.hub.ask(StopChat(chat)).await?;
    }
    for job in jobs {
        remote::cancel(ctx, job);
    }
    Ok(team)
}
