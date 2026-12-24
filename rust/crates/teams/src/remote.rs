//! Os membros que rodam numa VPS. Lá não há chat nem ferramentas: cada turno é uma chamada do executor de lá, com o
//! quadro no texto, e o que o membro diz à equipe volta em linhas de ação, aplicadas pelas mesmas regras das
//! ferramentas. Com o lugar fora do ar, o que é para ele espera (`held`) e ele acorda quando o lugar volta.

use std::{collections::HashMap, sync::Arc};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use vesta_contract::{new_id, now, places::*, teams::*};

use crate::{Ctx, board, note, prompt, short, stamp};

/// O turno que roda lá (`Member::job`).
#[derive(Clone, Serialize, Deserialize)]
struct RemoteTurn {
    id: String,
    place: String,
    at: i64,
}

fn turn_of(member: &Member) -> Option<RemoteTurn> {
    member.job.clone().and_then(|job| serde_json::from_value(job).ok())
}

/// Os lugares que os membros usam; vazio quando ninguém está numa VPS (não precisa do serviço dos lugares).
pub async fn places(ctx: &Ctx, teams: &[Team]) -> Result<Vec<PlaceBrief>> {
    let remote = teams.iter().any(|t| t.members.iter().any(Member::is_remote));
    if remote { ctx.hub.ask(PlaceBriefs).await } else { Ok(Vec::new()) }
}

/// Começar pede que cada VPS exista, tenha o executor desta versão e a IA do membro.
pub fn check(team: &Team, places: &[PlaceBrief]) -> Result<()> {
    let remote: Vec<&Member> = team.members.iter().filter(|m| m.is_remote()).collect();
    let place = |m: &Member| places.iter().find(|p| p.id == m.place);
    let names = |list: &[&Member]| list.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", ");
    let gone: Vec<&Member> = remote.iter().copied().filter(|m| place(m).is_none()).collect();
    if !gone.is_empty() {
        bail!("O lugar de {} não existe mais: escolha outro na equipe", names(&gone));
    }
    let mut old: Vec<&str> =
        remote.iter().filter_map(|m| place(m)).filter(|p| !p.runner_ready).map(|p| p.name.as_str()).collect();
    old.dedup();
    if !old.is_empty() {
        bail!("Atualize o executor de {} (Agents → Onde rodam) antes de começar a equipe", old.join(", "));
    }
    let far: Vec<&Member> =
        remote.into_iter().filter(|m| place(m).is_some_and(|p| !p.ais.contains(&m.provider))).collect();
    if !far.is_empty() {
        let names = names(&far);
        bail!(
            "A IA de {names} não está instalada na VPS: instale lá e leia o lugar de novo, ou troque na equipe"
        );
    }
    Ok(())
}

/// Os membros que não se alcançam agora, marcando o que espera por eles. Diz se marcou algo.
pub fn hold(team: &mut Team, places: &[PlaceBrief]) -> (Vec<String>, bool) {
    let reachable = |m: &Member| places.iter().any(|p| p.id == m.place && p.online);
    let away: Vec<String> =
        team.members.iter().filter(|m| m.is_remote() && !reachable(m)).map(|m| m.id.clone()).collect();
    let mut changed = false;
    for id in &away {
        let waiting: Vec<String> = team.inbox(id).map(|m| m.id.clone()).collect();
        for message in team.messages.iter_mut().filter(|m| waiting.contains(&m.id)) {
            changed |= message.extra.insert("held".into(), true.into()) != Some(true.into());
        }
    }
    (away, changed)
}

/// Um turno marcado mas ainda não mandado: o que foi preciso para desfazer se ele não sair.
pub struct Pending {
    member: String,
    turn: RemoteTurn,
    job: JobSpec,
    read_at: i64,
    inbox: Vec<String>,
}

/// Marca o membro como trabalhando e monta o pedido; [`send`] o leva depois de a equipe estar gravada.
pub fn begin(team: &mut Team, id: &str, project: &str, places: &[PlaceBrief]) -> Option<Pending> {
    let member = team.member(id)?;
    let place = places.iter().find(|p| p.id == member.place)?;
    let turn = RemoteTurn { id: new_id(), place: place.id.clone(), at: now() };
    let mut text = prompt::turn(team, member, project, Some(&place.name));
    text = format!("{text}\n\nO quadro agora:\n{}", prompt::board(team));
    let job = JobSpec {
        id: turn.id.clone(),
        provider: member.provider,
        model: member.model.clone(),
        mode: member.mode,
        prompt: text,
        folder: format!("{}/{}", team.id, member.id),
    };
    let inbox: Vec<String> = team.inbox(id).map(|m| m.id.clone()).collect();
    let read_at = member.read_at;
    let read = stamp(team);
    let m = team.member_mut(id)?;
    (m.busy, m.read_at, m.turns) = (true, read, m.turns + 1);
    m.job = Some(json!(turn));
    team.turns += 1;
    for message in team.messages.iter_mut().filter(|m| inbox.contains(&m.id)) {
        if message.extra.remove("held").is_some() {
            message.extra.insert("deliveredAt".into(), turn.at.into());
        }
    }
    Some(Pending { member: id.into(), turn, job, read_at, inbox })
}

/// Um lugar fora do ar devolve o turno à fila; qualquer outro erro pausa a equipe, para não insistir nele.
pub async fn send(ctx: Arc<Ctx>, team: String, pending: Pending) {
    let Pending { member, turn, job, read_at, inbox } = pending;
    let Err(error) = ctx.hub.ask(StartJob { place: turn.place.clone(), job }).await else { return };
    let undone = ctx.change(&team, |t| {
        let Some(m) = t.member_mut(&member) else { return Ok(()) };
        if turn_of(m).is_none_or(|now| now.id != turn.id) {
            return Ok(());
        }
        (m.busy, m.job, m.read_at, m.turns) = (false, None, read_at, m.turns.saturating_sub(1));
        let name = m.name.clone();
        t.turns = t.turns.saturating_sub(1);
        let error = format!("{error:#}");
        if error.starts_with(OFFLINE) {
            for message in t.messages.iter_mut().filter(|m| inbox.contains(&m.id)) {
                message.extra.insert("held".into(), true.into());
            }
        } else {
            t.status = TeamStatus::Paused;
            note(t, None, &format!("{name} não conseguiu começar na VPS: {}", short(&error)));
        }
        Ok(())
    });
    if let Err(e) = undone {
        eprintln!("Não deu para desfazer o turno na VPS: {e:#}");
    }
}

/// Para o turno lá sem segurar a pessoa: um lugar fora do ar demora a responder.
pub fn cancel(ctx: &Ctx, job: Value) {
    let Ok(RemoteTurn { id, place, .. }) = serde_json::from_value(job) else { return };
    let hub = ctx.hub.clone();
    ctx.hub.spawn(async move {
        hub.ask(StopJob { place: place.clone(), id: id.clone() }).await?;
        hub.ask(ClearJob { place, id }).await
    });
}

/// Lê cada lugar com turnos rodando uma vez e traz os que terminaram.
pub async fn collect(ctx: &Ctx) -> Result<()> {
    let mut running: HashMap<String, Vec<(String, String, RemoteTurn)>> = HashMap::new();
    for team in ctx.all()? {
        for m in team.members.iter().filter(|m| m.busy) {
            if let Some(turn) = turn_of(m) {
                running.entry(turn.place.clone()).or_default().push((team.id.clone(), m.id.clone(), turn));
            }
        }
    }
    for (place, turns) in running {
        let Ok(jobs) = ctx.hub.ask(PlaceJobs(place.clone())).await else { continue };
        for (team, member, turn) in turns {
            let job = jobs.iter().find(|j| j.id == turn.id);
            let result = match job {
                Some(Job { state: JobState::Done, result: Some(result), .. }) => result.clone(),
                // Sumiu de lá (a VPS reiniciou, a pasta foi apagada): o turno se perdeu e o membro fica livre.
                None if now() - turn.at > 60_000 => lost(),
                Some(Job { state: JobState::Lost, .. }) => lost(),
                _ => continue,
            };
            ctx.change(&team, |t| {
                finish(t, &member, &turn, &result);
                Ok(())
            })?;
            let _ = ctx.hub.ask(ClearJob { place: place.clone(), id: turn.id }).await;
        }
    }
    Ok(())
}

fn lost() -> JobResult {
    JobResult { status: "error".into(), error: "o turno se perdeu na VPS".into(), ..Default::default() }
}

fn finish(team: &mut Team, member: &str, turn: &RemoteTurn, result: &JobResult) {
    let today = day_of(now());
    let Some(m) = team.member_mut(member) else { return };
    // Parado pela pessoa (ou já em outro turno) enquanto se lia.
    if turn_of(m).is_none_or(|now| now.id != turn.id) {
        return;
    }
    (m.busy, m.job) = (false, None);
    let used = result.usage.as_ref().map_or(0, |u| u.input + u.cached + u.output);
    m.tokens += used;
    let prose: Vec<&str> = result.text.lines().filter(|l| action(l).is_none()).collect();
    let last = prose.iter().rev().map(|l| l.trim()).find(|l| !l.is_empty());
    m.last_line = last.unwrap_or_default().chars().take(200).collect();
    let reply: String = prose.join("\n").trim().chars().take(4000).collect();
    m.extra.insert("lastReply".into(), reply.into());
    let me = m.clone();
    if team.spent.day != today {
        team.spent = Spent { day: today, tokens: 0 };
    }
    team.spent.tokens += used;
    if result.status != "ok" {
        let why = if result.error.is_empty() { "falhou" } else { &result.error };
        note(team, None, &format!("{} parou no meio do turno na VPS: {}", me.name, short(why)));
    }
    let mut bad = 0;
    for (tool, args) in result.text.lines().filter_map(action) {
        let done = match args {
            Some(args) => apply(team, &me, tool, &args),
            None => {
                bad += 1;
                continue;
            }
        };
        if let Err(e) = done {
            let tool = tool.trim_start_matches("vesta_team_");
            note(team, None, &format!("{}: {tool} recusado ({})", me.name, short(&e.to_string())));
        }
    }
    if bad > 0 {
        note(team, None, &format!("{}: {bad} linha(s) de ação sem JSON válido foram ignoradas.", me.name));
    }
}

/// Uma linha de ação, com ou sem marcação em volta: a ferramenta e os argumentos (`None`: JSON inválido).
fn action(line: &str) -> Option<(&str, Option<Value>)> {
    let mark = |c: char| c.is_whitespace() || "`*-".contains(c);
    let line = line.trim_start_matches(mark);
    let tool = ["vesta_team_send", "vesta_team_task", "vesta_team_move"]
        .into_iter()
        .find(|tool| line.starts_with(tool))?;
    let rest = line[tool.len()..].trim_start_matches(|c: char| c.is_whitespace() || ":(".contains(c));
    let rest = rest.trim_end_matches(|c: char| mark(c) || c == ')');
    if !rest.starts_with('{') || !rest.ends_with('}') {
        return None;
    }
    Some((tool, serde_json::from_str::<Value>(rest).ok().filter(Value::is_object)))
}

fn apply(team: &mut Team, me: &Member, tool: &str, args: &Value) -> Result<()> {
    let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    match tool {
        "vesta_team_send" => board::send_from(team, me, &text("para"), &text("texto"), &text("tipo")),
        "vesta_team_task" => board::task_from(team, me, &text("para"), &text("titulo"), &text("detalhe")),
        _ => board::move_from(team, me, &text("id"), &text("coluna"), &text("nota"), &text("para")),
    }
    .map(drop)
}
