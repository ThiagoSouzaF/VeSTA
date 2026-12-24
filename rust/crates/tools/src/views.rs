//! O que as IAs leem de uma quest e dos chats das etapas, sem mudar nada.

use anyhow::Result;
use chrono::{DateTime, SecondsFormat};
use serde_json::{Value, json};
use vesta_contract::{
    ai::Connections,
    chat::*,
    quests::{GetQuest, Quest},
};
use vesta_hub::Hub;

/// Caracteres de texto por página (as atividades vêm por cima, limitadas).
const PAGE_BUDGET: usize = 14_000;
const MAX_LINES: usize = 30;
const MAX_HISTORY: usize = 100_000;

fn iso(at: i64) -> Option<String> {
    DateTime::from_timestamp_millis(at).map(|t| t.to_rfc3339_opts(SecondsFormat::Millis, true))
}

fn clip(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        return value.to_owned();
    }
    format!("{}…", value.chars().take(max - 1).collect::<String>())
}

fn flat(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A quest inteira, com as IAs disponíveis e quem está respondendo.
pub async fn quest_state(hub: &Hub, id: &str) -> Result<Value> {
    let q = hub.ask(GetQuest(id.into())).await?;
    let running = hub.ask(Running).await?;
    let installed: serde_json::Map<String, Value> = hub
        .ask(Connections::default())
        .await?
        .into_iter()
        .filter(|c| c.exe.is_some())
        .map(|c| (c.provider.id().into(), json!({ "models": c.models })))
        .collect();
    let p = q.progress();
    let steps: Vec<Value> = q
        .steps
        .iter()
        .map(|s| {
            let answering = s.chat_id.as_ref().is_some_and(|c| running.contains(c));
            json!({
                "id": s.id, "titulo": s.title, "tipo": s.kind, "status": s.status, "ia": s.provider,
                "modelo": s.model, "modo": s.mode, "dependeDe": s.depends_on, "chatId": s.chat_id,
                "tentativas": s.attempts, "respondendo": answering, "instrucoes": s.instructions,
                "resultado": s.result,
            })
        })
        .collect();
    let journal: Vec<String> = q.log[q.log.len().saturating_sub(15)..]
        .iter()
        .map(|e| {
            let time = iso(e.at).and_then(|t| t.get(11..19).map(str::to_owned)).unwrap_or_default();
            format!("{time} {}", e.text)
        })
        .collect();
    Ok(json!({
        "id": q.id, "titulo": q.title, "situacao": q.status, "motivoPausa": q.pause_reason,
        "objetivo": q.goal, "diretrizes": q.guidelines, "maxParalelo": q.max_parallel,
        "progresso": format!("{}/{} etapas", p.done, p.total), "iasDisponiveis": installed,
        "planejamento": q.planning.as_ref().map(|p| json!({ "status": p.status, "erro": p.error })),
        "etapas": steps, "resumo": (!q.summary.is_empty()).then_some(&q.summary), "diario": journal,
    }))
}

/// Uma coisa que a IA fez (ou faz) numa resposta.
struct Task<'a> {
    kind: &'a str,
    label: &'a str,
    detail: &'a str,
    result: &'a str,
    status: TaskStatus,
    detached: bool,
    started_at: Option<i64>,
    task_id: Option<&'a str>,
}

fn activity_task(a: &Activity) -> Task<'_> {
    let kind = match a.kind.as_deref() {
        Some("monitor") => "monitor",
        _ if a.background => "background",
        Some(kind @ ("command" | "file" | "search" | "web" | "mcp")) => kind,
        _ => "tool",
    };
    Task {
        kind,
        label: a.title.as_deref().filter(|t| !t.is_empty()).unwrap_or(&a.label),
        detail: a.detail.as_deref().unwrap_or_default(),
        result: "",
        status: a.status,
        detached: a.detached,
        started_at: a.started_at,
        task_id: a.task_id.as_deref(),
    }
}

/// As tarefas de uma resposta, cada subagente seguido das etapas dele. Sem ninguém respondendo, o que ficou marcado
/// como rodando numa resposta interrompida conta como parado.
fn tasks(message: &Message, live: bool) -> Vec<Task<'_>> {
    let mut out: Vec<Task<'_>> = message.activities.iter().map(activity_task).collect();
    for s in &message.subagents {
        out.push(Task {
            kind: "subagent",
            label: if s.label.is_empty() { &s.subagent_type } else { &s.label },
            detail: &s.subagent_type,
            result: &s.result,
            status: s.status,
            detached: false,
            started_at: Some(s.started_at),
            task_id: s.extra.get("taskId").and_then(Value::as_str),
        });
        out.extend(s.steps.iter().map(activity_task));
    }
    if !live && message.status == TurnStatus::Running {
        for task in out.iter_mut().filter(|t| t.status == TaskStatus::Running) {
            task.status = TaskStatus::Stopped;
        }
    }
    out
}

fn summarize(message: &Message, live: bool) -> Option<Value> {
    let tasks = tasks(message, live);
    if tasks.is_empty() {
        return None;
    }
    let count = |f: fn(&str) -> bool| tasks.iter().filter(|t| f(t.kind)).count();
    let subagents = count(|k| k == "subagent");
    let commands = count(|k| k == "command");
    let background = count(|k| k == "background" || k == "monitor");
    let others = tasks.len() - subagents - commands - background;
    let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let summary = [
        (subagents, plural(subagents, "subagente", "subagentes")),
        (commands, plural(commands, "comando", "comandos")),
        (background, format!("{background} em segundo plano")),
        (others, plural(others, "ferramenta", "ferramentas")),
    ];
    let summary: Vec<String> = summary.into_iter().filter(|(n, _)| *n > 0).map(|(_, s)| s).collect();
    let mut lines: Vec<String> = tasks
        .iter()
        .take(MAX_LINES)
        .map(|t| {
            let status = format!("{:?}", t.status).to_lowercase();
            let detached = if t.detached { ", segundo plano" } else { "" };
            let mut line = format!("[{status}{detached}] {} · {}", t.kind, clip(t.label, 100));
            if !t.detail.is_empty() {
                line += &format!(" — {}", clip(&flat(t.detail), 140));
            }
            if !t.result.is_empty() {
                line += &format!(" => {}", clip(&flat(t.result), 300));
            }
            line
        })
        .collect();
    if tasks.len() > MAX_LINES {
        lines.push(format!("… mais {} itens", tasks.len() - MAX_LINES));
    }
    Some(json!({ "resumo": summary.join(" · "), "itens": lines }))
}

async fn history(hub: &Hub, chat: &str) -> Result<Page> {
    hub.ask(Messages { chat: chat.into(), before: None, limit: MAX_HISTORY }).await
}

/// Uma página do histórico. O cursor é a mensagem (`desde`) mais a posição dentro dela (`deslocamento`): uma resposta
/// longa se divide em páginas em vez de ser cortada, então a conversa toda é alcançável.
pub async fn read_chat(hub: &Hub, chat: &ChatHead, args: &Value, live: bool) -> Result<Value> {
    let all = history(hub, &chat.id).await?.messages;
    let number = |key: &str| args[key].as_u64().unwrap_or(0) as usize;
    let mut i = number("desde").min(all.len());
    let mut offset = number("deslocamento");
    let limit = match number("limite") {
        0 => 8,
        n => n.min(30),
    };
    let (mut out, mut used, mut next) = (Vec::new(), 0, None);
    while i < all.len() && out.len() < limit {
        let m = &all[i];
        let total = m.text.chars().count();
        let room = PAGE_BUDGET.saturating_sub(used).max(500);
        let start = offset.min(total);
        let slice: String = m.text.chars().skip(start).take(room).collect();
        let taken = slice.chars().count();
        let end = start + taken;
        let mut item = json!({ "index": i, "role": m.role, "texto": slice });
        if m.role == Role::Assistant {
            let by = m.provider.map(|p| p.id().to_owned()).into_iter();
            let by: Vec<String> = by.chain((!m.model.is_empty()).then(|| m.model.clone())).collect();
            item["status"] = json!(m.status);
            item["ia"] = json!(by.join(" / "));
            if offset == 0
                && let Some(done) = summarize(m, live)
            {
                item["atividades"] = done;
            }
        }
        if let Some(at) = iso(m.created_at).filter(|_| m.created_at > 0) {
            item["em"] = json!(at);
        }
        if start > 0 || end < total {
            item["trecho"] = json!([start, end, total]);
        }
        if let Some(error) = &m.error {
            item["erro"] = json!(clip(error, 600));
        }
        let files: Vec<String> = m.attachments().into_iter().map(|a| a.name).collect();
        if !files.is_empty() {
            item["anexos"] = json!(files);
        }
        out.push(item);
        used += taken;
        if end < total {
            next = Some(json!({ "desde": i, "deslocamento": end }));
            break;
        }
        (i, offset) = (i + 1, 0);
        if used >= PAGE_BUDGET {
            break;
        }
    }
    if next.is_none() && i < all.len() {
        next = Some(json!({ "desde": i, "deslocamento": 0 }));
    }
    let by: Vec<&str> =
        [chat.provider.id(), chat.model.as_str()].into_iter().filter(|p| !p.is_empty()).collect();
    Ok(json!({
        "chatId": chat.id, "titulo": chat.title, "ia": by.join(" / "), "respondendo": live, "total": all.len(),
        "mensagens": out, "proximo": next,
    }))
}

/// O que ainda está rodando nos chats da quest.
pub async fn activity(hub: &Hub, q: &Quest) -> Result<Value> {
    let running = hub.ask(Running).await?;
    let mut chats = Vec::new();
    for step in &q.steps {
        let Some(chat) = &step.chat_id else { continue };
        let live = running.contains(chat);
        // Um chat apagado não tem nada rodando.
        let request = Messages { chat: chat.clone(), before: None, limit: 2 };
        let messages = hub.ask(request).await.map(|p| p.messages).unwrap_or_default();
        let Some(last) = messages.iter().rev().find(|m| m.role == Role::Assistant) else { continue };
        let mut pending: Vec<Value> = tasks(last, live)
            .into_iter()
            .filter(|t| t.status == TaskStatus::Running)
            .map(|t| {
                json!({ "tipo": t.kind, "titulo": clip(t.label, 100), "detalhe": clip(t.detail, 200),
                    "desde": t.started_at.and_then(iso), "segundoPlano": t.detached, "taskId": t.task_id,
                    "encerravel": t.task_id.is_some() })
            })
            .collect();
        if live {
            pending.insert(0, json!({ "tipo": "resposta", "titulo": "Resposta", "encerravel": false }));
        }
        if !pending.is_empty() {
            chats.push(json!({ "etapa": step.id, "titulo": step.title, "chatId": chat,
                "respondendo": live, "tarefas": pending }));
        }
    }
    Ok(json!({ "situacao": q.status, "chats": chats }))
}
