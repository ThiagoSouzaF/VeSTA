//! O quadro e as mensagens, do lado dos agents (ferramentas `vesta_team_*`). O chat diz quem está falando.

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use vesta_contract::{new_id, teams::*};

use crate::{Ctx, MAX_MESSAGE, post, prompt, stamp};

/// A equipe e o membro donos de um chat.
fn speaker(ctx: &Ctx, chat: &str) -> Result<(String, String)> {
    let head = ctx.store.chat(chat)?;
    let text = |key: &str| head.extra.get(key).and_then(Value::as_str).map(str::to_owned);
    let not_team = "Este chat não é de uma equipe";
    Ok((text("teamId").context(not_team)?, text("memberId").context(not_team)?))
}

/// Uma ação de um membro na equipe dele.
fn act(ctx: &Ctx, chat: &str, action: impl FnOnce(&mut Team, Member) -> Result<Value>) -> Result<Value> {
    let (team, me) = speaker(ctx, chat)?;
    let (_, out) = ctx.edit(&team, |t| {
        let me = t.member(&me).cloned().context("Este chat não é de uma equipe")?;
        action(t, me)
    })?;
    Ok(out)
}

fn who(team: &Team, name: &str) -> Result<String> {
    team.resolve(name).with_context(|| {
        let names: Vec<&str> = team.members.iter().map(|m| m.name.as_str()).collect();
        format!("Ninguém na equipe se chama \"{name}\". A equipe: {} e voce (a pessoa).", names.join(", "))
    })
}

pub fn show(ctx: &Ctx, request: TeamBoard) -> Result<Value> {
    let (team, _) = speaker(ctx, &request.chat)?;
    Ok(prompt::board(&ctx.load(&team)?))
}

pub fn send(ctx: &Ctx, TeamSend { chat, to, text, kind }: TeamSend) -> Result<Value> {
    act(ctx, &chat, |team, me| send_from(team, &me, &to, &text, &kind))
}

pub fn send_from(team: &mut Team, me: &Member, to: &str, text: &str, kind: &str) -> Result<Value> {
    let to = who(team, to)?;
    if to == me.id {
        bail!("Mande para outro agent (ou para \"voce\").");
    }
    let text = text.trim();
    if text.is_empty() {
        bail!("A mensagem está vazia.");
    }
    let said = match kind.to_lowercase().as_str() {
        "resposta" => MessageKind::Answer,
        "revisao" | "revisão" => MessageKind::Review,
        "tarefa" => MessageKind::Task,
        "sim" => MessageKind::Human,
        _ => MessageKind::Ask,
    };
    let asks = to == HUMAN;
    let shown = if asks && said != MessageKind::Answer { MessageKind::Human } else { said };
    post(team, Some(&me.id), Some(&to), shown, text);
    if asks {
        team.asks.push(Ask {
            id: new_id(),
            at: team.updated_at,
            from: me.id.clone(),
            text: text.chars().take(MAX_MESSAGE).collect(),
            kind: if said == MessageKind::Human { AskKind::Human } else { AskKind::Ask },
            ..Default::default()
        });
        return Ok(json!({ "entregue": "Você (a pessoa)",
            "aviso": "A pessoa responde quando puder; você acorda com a resposta. Até lá, não repita a pergunta." }));
    }
    let name = team.name_of(&to);
    Ok(json!({ "entregue": name, "aviso": format!("{name} acorda para ler quando estiver livre.") }))
}

pub fn new_task(ctx: &Ctx, TeamNewTask { chat, to, title, detail }: TeamNewTask) -> Result<Value> {
    act(ctx, &chat, |team, me| task_from(team, &me, &to, &title, &detail))
}

pub fn task_from(team: &mut Team, me: &Member, to: &str, title: &str, detail: &str) -> Result<Value> {
    if !me.lead {
        bail!("Só o líder cria tarefas. Peça ao líder com vesta_team_send.");
    }
    let assignee = who(team, to)?;
    if assignee == HUMAN {
        bail!("Tarefas são para os agents; para a pessoa, use vesta_team_send com para=\"voce\".");
    }
    if team.tasks.len() >= MAX_TASKS {
        bail!("O quadro já tem tarefas demais; feche algumas antes.");
    }
    let title: String = title.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(140).collect();
    if title.is_empty() {
        bail!("A tarefa precisa de um título.");
    }
    let detail: String = detail.trim().chars().take(1200).collect();
    let number = |id: &str| id.trim_start_matches('T').parse::<u32>().unwrap_or(0);
    let id = format!("T{}", team.tasks.iter().map(|t| number(&t.id)).max().unwrap_or(0) + 1);
    let at = stamp(team);
    let mut told = format!("{id}: {title}");
    if !detail.is_empty() {
        told = format!("{told} — {detail}");
    }
    team.tasks.push(Task {
        id: id.clone(),
        title,
        detail,
        assignee: assignee.clone(),
        by: me.id.clone(),
        at,
        updated_at: at,
        ..Default::default()
    });
    post(team, Some(&me.id), Some(&assignee), MessageKind::Task, &told);
    Ok(json!({ "tarefa": id, "com": team.name_of(&assignee) }))
}

pub fn move_task(ctx: &Ctx, request: TeamMoveTask) -> Result<Value> {
    let TeamMoveTask { chat, id, column, note, reviewer } = request;
    act(ctx, &chat, |team, me| move_from(team, &me, &id, &column, &note, &reviewer))
}

pub fn move_from(
    team: &mut Team,
    me: &Member,
    id: &str,
    column: &str,
    note: &str,
    reviewer: &str,
) -> Result<Value> {
    let wanted = id.to_uppercase();
    let index = team.tasks.iter().position(|t| t.id == wanted);
    let index =
        index.with_context(|| format!("Tarefa não encontrada: {id}. Veja o quadro com vesta_team_board."))?;
    let task = team.tasks[index].clone();
    // Quem está com ela, o líder e, enquanto está em revisão, quem foi chamado a revisar.
    let reviews = task.column == Column::Review && task.reviewer.as_deref() == Some(&me.id);
    if task.assignee != me.id && !me.lead && !reviews {
        let owner = team.name_of(&task.assignee);
        bail!("Só {owner}, quem revisa ou o líder movem a {}.", task.id);
    }
    let column = match column.to_lowercase().replace(' ', "_").as_str() {
        "a_fazer" | "fazer" => Column::Todo,
        "fazendo" => Column::Doing,
        "revisao" | "revisão" => Column::Review,
        "feito" => Column::Done,
        _ => bail!("Coluna inválida. Use a_fazer, fazendo, revisao ou feito."),
    };
    let reviewer = match column == Column::Review && !reviewer.is_empty() {
        true => Some(who(team, reviewer)?),
        false => None,
    };
    let said: String = note.trim().chars().take(600).collect();
    let at = stamp(team);
    let moved = &mut team.tasks[index];
    (moved.column, moved.updated_at) = (column, at);
    if !said.is_empty() {
        moved.note.clone_from(&said);
    }
    if let Some(reviewer) = reviewer {
        team.tasks[index].reviewer = Some(reviewer.clone());
        let mut told = format!("{} pronta para revisão: {}", task.id, task.title);
        if !said.is_empty() {
            told = format!("{told} — {said}");
        }
        post(team, Some(&me.id), Some(&reviewer), MessageKind::Review, &told);
    }
    // Devolvida: quem está com ela fica sabendo por quê.
    if column == Column::Todo && task.assignee != me.id {
        let why = if said.is_empty() { "veja o quadro." } else { &said };
        let told = format!("{} voltou: {why}", task.id);
        post(team, Some(&me.id), Some(&task.assignee), MessageKind::Review, &told);
    }
    Ok(json!({ "tarefa": task.id, "coluna": column.label() }))
}
