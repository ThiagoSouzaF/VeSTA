//! As conversas como sessões do AI Memory. O VeSTA faz o papel dos ganchos nativos (nada é instalado nas IAs): manda o
//! ciclo de vida de cada trecho e, quando ele termina (30 min parado, troca de IA ou projeto, app reaberto), fecha no
//! servidor e deixa esperando a consolidação. Uma única tarefa processa os pedidos, na ordem em que chegaram.

use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
    time::Duration,
};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use vesta_contract::{
    ai::Provider,
    chat::{ChatHead, Message, TaskStatus, TurnStatus},
    memory::HandoffFrom,
    new_id, now,
    redact::redact,
};

use crate::{
    Memory,
    consolidate::Waiting,
    consolidator, handoff,
    protocol::HookEvent,
    recall::{SENT, SentNotes},
    text::clip,
};

pub const IDLE: Duration = Duration::from_secs(30 * 60);
const MAX_TOOLS: usize = 30;
const MAX_ATTEMPTS: u32 = 3;
/// Os trechos abertos, por chat.
const OPEN: &str = "memorySessions";
/// Trechos fechados que o servidor ainda precisa saber; gravados para uma falha ser tentada de novo.
pub const PENDING: &str = "memoryPending";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Session {
    pub id: String,
    pub provider: Provider,
    pub project_id: Option<String>,
    pub started_at: i64,
    pub last_at: i64,
    pub turns: u32,
    /// Conta os eventos, para cada um ter identidade estável.
    pub seq: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Pending {
    pub session: Session,
    pub chat_id: String,
    pub reason: String,
    pub attempts: u32,
}

type Open = BTreeMap<String, Session>;

pub enum Job {
    Started {
        chat: String,
        text: String,
    },
    Ended {
        chat: String,
        reply: Arc<Message>,
    },
    Handoff {
        chat: String,
        from: HandoffFrom,
    },
    Forget(String),
    Recover,
    /// Responde quando tudo o que veio antes já foi processado.
    Flush(oneshot::Sender<()>),
}

impl Memory {
    pub fn queue(&self, job: Job) -> Result<()> {
        self.jobs.send(job).map_err(|_| anyhow::anyhow!("A memória foi encerrada"))
    }

    pub fn fail(&self, error: &anyhow::Error) {
        let message = clip(&redact(&format!("{error:#}")), 300);
        *self.session_error.lock().unwrap_or_else(|p| p.into_inner()) = Some(message);
        self.changed();
    }
}

pub fn open_count(memory: &Memory) -> Result<usize> {
    Ok(memory.record::<Open>(OPEN)?.len())
}

pub async fn worker(memory: Arc<Memory>, mut queue: mpsc::UnboundedReceiver<Job>, idle: Duration) {
    // Chats respondendo agora: um turno longo não conta como conversa parada.
    let mut busy = HashSet::new();
    let mut tick =
        tokio::time::interval((idle / 2).clamp(Duration::from_millis(10), Duration::from_secs(30)));
    loop {
        let outcome = tokio::select! {
            job = queue.recv() => match job {
                Some(job) => run(&memory, job, &mut busy).await,
                None => break,
            },
            _ = tick.tick() => close_idle(&memory, idle, &busy).await,
        };
        if let Err(e) = outcome {
            memory.fail(&e);
        }
    }
}

async fn run(memory: &Memory, job: Job, busy: &mut HashSet<String>) -> Result<()> {
    match job {
        Job::Started { chat, text } => {
            busy.insert(chat.clone());
            started(memory, &chat, &text).await
        }
        Job::Ended { chat, reply } => {
            busy.remove(&chat);
            ended(memory, &chat, &reply).await
        }
        Job::Handoff { chat, from } => handoff::leave(memory, &chat, from).await,
        Job::Forget(chat) => {
            busy.remove(&chat);
            forget(memory, &chat).await
        }
        Job::Recover => {
            for chat in memory.record::<Open>(OPEN)?.into_keys() {
                detach(memory, &chat, "app-restart")?;
            }
            drain(memory).await
        }
        Job::Flush(done) => {
            let _ = done.send(());
            Ok(())
        }
    }
}

async fn close_idle(memory: &Memory, idle: Duration, busy: &HashSet<String>) -> Result<()> {
    let limit = now() - i64::try_from(idle.as_millis()).unwrap_or(i64::MAX);
    let open = memory.record::<Open>(OPEN)?;
    let stale: Vec<_> =
        open.into_iter().filter(|(chat, s)| s.last_at <= limit && !busy.contains(chat)).collect();
    if stale.is_empty() {
        return Ok(());
    }
    for (chat, _) in stale {
        detach(memory, &chat, "idle")?;
    }
    drain(memory).await
}

pub(crate) fn captures(memory: &Memory, chat: &ChatHead) -> Result<bool> {
    let capture = memory.settings()?.extra.get("capture") != Some(&Value::Bool(false));
    Ok(capture && memory.enabled(chat)?)
}

fn save(memory: &Memory, chat: &str, session: &Session) -> Result<()> {
    memory.update(OPEN, |open: &mut Open| {
        open.insert(chat.to_owned(), session.clone());
    })
}

/// Tira o trecho dos abertos e o põe na fila do servidor.
pub(crate) fn detach(memory: &Memory, chat: &str, reason: &str) -> Result<()> {
    let Some(session) = memory.update(OPEN, |open: &mut Open| open.remove(chat))? else { return Ok(()) };
    let item = Pending { session, chat_id: chat.into(), reason: reason.into(), attempts: 0 };
    memory.update(PENDING, |list: &mut Vec<Pending>| list.push(item))?;
    memory.changed();
    Ok(())
}

pub(crate) fn cwd(memory: &Memory, project: Option<&str>) -> Result<String> {
    Ok(memory.project(project)?.map(|p| p.path).unwrap_or_default())
}

fn event<'a>(
    memory: &Memory,
    s: &'a mut Session,
    name: &'a str,
    mut payload: Value,
) -> Result<HookEvent<'a>> {
    payload["session_id"] = json!(s.id);
    payload["cwd"] = json!(cwd(memory, s.project_id.as_deref())?);
    let event_id = if name.starts_with("session-") {
        name.to_owned()
    } else {
        s.seq += 1;
        s.seq.to_string()
    };
    Ok(HookEvent { event: name, provider: s.provider, project: s.project_id.as_deref(), payload, event_id })
}

async fn post(
    memory: &Memory,
    chat: Option<&str>,
    s: &mut Session,
    name: &str,
    payload: Value,
) -> Result<()> {
    let event = event(memory, s, name, payload)?;
    let outcome = memory.client.batch(std::slice::from_ref(&event)).await;
    drop(event);
    // O contador avança mesmo na falha: o evento seguinte é outro.
    if let Some(chat) = chat {
        save(memory, chat, s)?;
    }
    outcome.map(drop)
}

/// Antes de a IA responder: abre um trecho se preciso e registra o pedido.
async fn started(memory: &Memory, id: &str, text: &str) -> Result<()> {
    let chat = memory.store.chat(id)?;
    if !captures(memory, &chat)? {
        return Ok(());
    }
    let mut open = memory.record::<Open>(OPEN)?.remove(id);
    if open.as_ref().is_some_and(|s| s.provider != chat.provider || s.project_id != chat.project_id) {
        detach(memory, id, "switch")?;
        if let Err(e) = drain(memory).await {
            memory.fail(&e);
        }
        open = None;
    }
    let mut session = match open {
        Some(session) => session,
        None => {
            let mut session = Session {
                id: new_id(),
                provider: chat.provider,
                project_id: chat.project_id.clone(),
                started_at: now(),
                last_at: now(),
                ..Default::default()
            };
            save(memory, id, &session)?;
            memory.changed();
            post(memory, Some(id), &mut session, "session-start", json!({ "source": "startup" })).await?;
            session
        }
    };
    session.last_at = now();
    post(memory, Some(id), &mut session, "user-prompt", json!({ "prompt": clip(&redact(text), 8000) })).await
}

/// Depois da resposta (ou da falha): as ferramentas usadas e um trecho do texto.
async fn ended(memory: &Memory, id: &str, reply: &Message) -> Result<()> {
    let Some(mut session) = memory.record::<Open>(OPEN)?.remove(id) else { return Ok(()) };
    let chat = memory.store.chat(id)?;
    if !captures(memory, &chat)? {
        detach(memory, id, "disabled")?;
        return drain(memory).await;
    }
    let outcome = report(memory, id, &mut session, reply).await;
    if reply.status == TurnStatus::Done {
        session.turns += 1;
    }
    session.last_at = now();
    save(memory, id, &session)?;
    outcome
}

async fn report(memory: &Memory, chat: &str, session: &mut Session, reply: &Message) -> Result<()> {
    let tools: Vec<_> = reply.activities.iter().filter(|a| a.kind.as_deref() != Some("memory")).collect();
    for tool in &tools[tools.len().saturating_sub(MAX_TOOLS)..] {
        let label = if tool.label.is_empty() { "ferramenta" } else { &tool.label };
        let status = match tool.status {
            TaskStatus::Running => "running",
            TaskStatus::Done => "done",
            TaskStatus::Error => "error",
            TaskStatus::Stopped => "stopped",
        };
        let payload = json!({
            "tool_name": clip(&redact(label), 80),
            "tool_input": { "detail": clip(&redact(tool.detail.as_deref().unwrap_or_default()), 600) },
            "tool_response": { "status": status },
        });
        post(memory, Some(chat), session, "post-tool-use", payload).await?;
    }
    let done = reply.status == TurnStatus::Done;
    let answer = if done { clip(&redact(&reply.text), 8000) } else { String::new() };
    let mut payload = json!({});
    if !answer.is_empty() {
        payload["last_assistant_message"] = json!(answer);
    }
    // A captura da resposta pelo binário só existe para Claude Code e Codex.
    if !answer.is_empty() && matches!(session.provider, Provider::Claude | Provider::Codex) {
        payload["session_id"] = json!(session.id);
        payload["cwd"] = json!(cwd(memory, session.project_id.as_deref())?);
        payload["hook_event_name"] = json!("Stop");
        return memory.client.stop_with_answer(session.provider, &payload).await;
    }
    post(memory, Some(chat), session, "stop", payload).await
}

/// Fecha no servidor os trechos que esperam, um por vez. Os que falham ficam para a próxima.
pub(crate) async fn drain(memory: &Memory) -> Result<()> {
    let mut failure = None;
    for item in memory.record::<Vec<Pending>>(PENDING)? {
        let mut session = item.session.clone();
        let outcome = post(memory, None, &mut session, "session-end", json!({ "reason": item.reason })).await;
        let done = outcome.is_ok();
        memory.update(PENDING, |list: &mut Vec<Pending>| {
            for pending in list.iter_mut().filter(|p| p.session.id == item.session.id) {
                pending.attempts = if done { MAX_ATTEMPTS } else { pending.attempts + 1 };
            }
            list.retain(|p| p.attempts < MAX_ATTEMPTS);
        })?;
        match outcome {
            // Só um chat que ainda existe e teve um turno completo é consolidado.
            Ok(()) if session.turns > 0 && memory.store.chat(&item.chat_id).is_ok() => {
                consolidator::enqueue(memory, Waiting::of(&item.session, &item.chat_id))?
            }
            Ok(()) => {}
            Err(e) => failure = Some(e),
        }
        memory.changed();
    }
    failure.map_or(Ok(()), Err)
}

/// Um chat apagado não é consolidado: o conteúdo não deve sobreviver a ele.
async fn forget(memory: &Memory, chat: &str) -> Result<()> {
    consolidator::forget(memory, chat)?;
    memory.update(SENT, |sent: &mut SentNotes| {
        sent.remove(chat);
    })?;
    memory.update(OPEN, |open: &mut Open| {
        if let Some(session) = open.get_mut(chat) {
            session.turns = 0;
        }
    })?;
    detach(memory, chat, "deleted")?;
    drain(memory).await
}
