//! Os eventos do hub viram os eventos que o celular lê, em lotes de ~50 ms. Uma tarefa só cuida disto e dos retratos
//! completos, para um nunca se misturar com o outro.
//!
//! O celular conhece dois tipos de novidade: pedaços de uma resposta (`text`, `activity`, `subagent`, `permission`) e
//! `state`, que troca por inteiro os chats que mudaram.

use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
    time::Duration,
};

use anyhow::Result;
use serde_json::{Value, json};
use tokio::{
    sync::{mpsc, oneshot},
    time::{Instant, sleep_until},
};
use vesta_contract::{
    Event,
    chat::*,
    event::Domain,
    project::Projects,
    quests::Quests,
    settings::{GetSettings, Theme},
};
use vesta_hub::{Events, Hub};

use crate::{clients::Clients, quests, view};

const BATCH: Duration = Duration::from_millis(50);
const PAGE: usize = 80;
/// Pedidos de permissão lembrados por chat.
const KEPT_PERMISSIONS: usize = 50;

/// Pede o retrato completo do que o celular pode ver.
pub type Snapshot = oneshot::Sender<Result<Value>>;

struct Feed {
    hub: Hub,
    clients: Arc<Clients>,
    /// As respostas em andamento: a cópia no disco está alguns segundos atrás.
    live: HashMap<String, Message>,
    /// Por chat: (mensagem, pedido).
    permissions: HashMap<String, Vec<(String, Permission)>>,
    batch: Vec<Value>,
    changed: BTreeSet<String>,
    /// Algo fora das mensagens mudou (projetos, preferências, quem está respondendo, lista de chats).
    state: bool,
    due: Option<Instant>,
}

pub async fn run(hub: Hub, mut events: Events, mut asks: mpsc::Receiver<Snapshot>, clients: Arc<Clients>) {
    let mut feed = Feed {
        hub,
        clients,
        live: HashMap::new(),
        permissions: HashMap::new(),
        batch: Vec::new(),
        changed: BTreeSet::new(),
        state: false,
        due: None,
    };
    loop {
        let due = feed.due;
        tokio::select! {
            event = events.recv() => match event {
                Some(event) => feed.on(event).await,
                None => break,
            },
            Some(reply) = asks.recv() => {
                // O que já aconteceu entra no retrato e sai antes dele, para nada chegar em dobro.
                for _ in 0..events.len() {
                    let Ok(event) = events.try_recv() else { break };
                    feed.on(event).await;
                }
                feed.flush().await;
                let snapshot = feed.snapshot().await;
                // O celular pode ter desistido.
                let _ = reply.send(snapshot);
            }
            _ = sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => feed.flush().await,
        }
        // Um fluxo de eventos sem pausa não adia o envio para sempre.
        if feed.due.is_some_and(|due| due <= Instant::now()) {
            feed.flush().await;
        }
    }
}

impl Feed {
    async fn on(&mut self, event: Event) {
        let mut urgent = false;
        match event {
            // Só interessa à janela deste computador.
            Event::Called | Event::Voice(_) => return,
            Event::Text { chat, message, text } => {
                if let Some(live) = self.live.get_mut(&chat).filter(|m| m.id == message) {
                    live.text += &text;
                }
                self.push_text(chat, message, text);
            }
            Event::Activity { chat, message, activity } => {
                if let Some(live) = self.live.get_mut(&chat).filter(|m| m.id == message) {
                    upsert(&mut live.activities, activity.clone(), |a| a.id.is_some() && a.id == activity.id);
                }
                let part = view::activity(&activity);
                self.push_part("activity", chat, message, part, "id");
            }
            Event::Subagent { chat, message, subagent } => {
                if let Some(live) = self.live.get_mut(&chat).filter(|m| m.id == message) {
                    upsert(&mut live.subagents, subagent.clone(), |s| s.tool_use_id == subagent.tool_use_id);
                }
                let part = view::subagent(&subagent);
                self.push_part("subagent", chat, message, part, "toolUseId");
            }
            Event::Permission(permission) => {
                urgent = true;
                self.permission(permission).await;
            }
            Event::Message { chat, message } => {
                if message.role == Role::Assistant && message.status == TurnStatus::Running {
                    self.live.insert(chat.clone(), (*message).clone());
                } else if self.live.get(&chat).is_some_and(|m| m.id == message.id) {
                    self.live.remove(&chat);
                }
                self.changed.insert(chat);
            }
            Event::ChatChanged(head) => {
                self.changed.insert(head.id);
            }
            Event::ChatRemoved { chat } => {
                self.live.remove(&chat);
                self.permissions.remove(&chat);
                self.changed.remove(&chat);
                self.state = true;
            }
            Event::TurnStarted { .. } => self.state = true,
            Event::TurnEnded { chat, status } => {
                urgent = true;
                self.live.remove(&chat);
                self.state = true;
                self.batch.push(json!({ "type": "chat-done", "chatId": chat, "status": status }));
            }
            Event::Changed(Domain::Projects | Domain::Settings | Domain::Quests) => self.state = true,
            Event::Changed(_) => {}
        }
        // Sem ninguém ouvindo só se guarda o que um retrato vai precisar.
        if self.clients.is_empty() {
            self.batch.clear();
            self.changed.clear();
            self.state = false;
            self.due = None;
        } else if urgent {
            self.flush().await;
        } else if self.due.is_none() && (self.state || !self.batch.is_empty() || !self.changed.is_empty()) {
            self.due = Some(Instant::now() + BATCH);
        }
    }

    fn push_text(&mut self, chat: String, message: String, text: String) {
        if let Some(last) = self.batch.last_mut()
            && last["type"] == "text"
            && last["chatId"] == *chat
            && last["messageId"] == *message
            && let Some(Value::String(all)) = last.get_mut("text")
        {
            all.push_str(&text);
            return;
        }
        self.batch.push(json!({ "type": "text", "chatId": chat, "messageId": message, "text": text }));
    }

    /// Atualizações seguidas da mesma atividade ou subagente: vale a última.
    fn push_part(&mut self, kind: &str, chat: String, message: String, part: Value, key: &str) {
        let event = json!({ "type": kind, "chatId": chat, "messageId": message, kind: part });
        let same = |old: &&mut Value| {
            old["type"] == kind
                && old["chatId"] == event["chatId"]
                && old["messageId"] == event["messageId"]
                && old[kind][key] == event[kind][key]
                && !event[kind][key].is_null()
        };
        match self.batch.iter_mut().rev().find(same) {
            Some(old) => *old = event,
            None => self.batch.push(event),
        }
    }

    async fn permission(&mut self, permission: Permission) {
        let chat = permission.chat_id.clone();
        let known = self.permissions.get(&chat).into_iter().flatten().find(|(_, p)| p.id == permission.id);
        let message = match known.map(|(m, _)| m.clone()).or(self.live.get(&chat).map(|m| m.id.clone())) {
            Some(id) => id,
            None => {
                let last = self.hub.ask(Messages { chat: chat.clone(), before: None, limit: 1 }).await;
                let Some(last) = last.ok().and_then(|mut page| page.messages.pop()) else { return };
                last.id.clone()
            }
        };
        self.batch.push(json!({
            "type": "permission", "chatId": chat, "messageId": message, "permission": permission,
        }));
        let list = self.permissions.entry(chat).or_default();
        match list.iter_mut().find(|(_, p)| p.id == permission.id) {
            Some(old) => old.1 = permission,
            None => list.push((message, permission)),
        }
        if list.len() > KEPT_PERMISSIONS {
            list.remove(0);
        }
    }

    async fn flush(&mut self) {
        self.due = None;
        let changed = std::mem::take(&mut self.changed);
        if std::mem::take(&mut self.state) || !changed.is_empty() {
            match self.state_event(&changed).await {
                Ok(state) => self.batch.push(state),
                Err(e) => crate::refusal::log(&format!("estado não enviado: {e:#}")),
            }
        }
        let events = std::mem::take(&mut self.batch);
        if !events.is_empty() {
            self.clients.broadcast(&json!({ "t": "events", "events": events }).to_string());
        }
    }

    /// Tudo menos os chats.
    async fn lite(&self) -> Result<Value> {
        let settings = self.hub.ask(GetSettings).await?;
        let theme = if settings.theme == Theme::Paper { "paper" } else { "ink" };
        let projects = self.hub.ask(Projects).await?;
        let projects: Vec<Value> = projects.iter().map(|p| json!({ "id": p.id, "name": p.name })).collect();
        Ok(json!({
            "settings": { "theme": theme, "fontScale": settings.font_scale },
            "projects": projects,
            "quests": self.hub.ask(Quests).await?.iter().map(quests::view).collect::<Vec<_>>(),
            "running": self.hub.ask(Running).await?,
            "appVersion": env!("CARGO_PKG_VERSION"),
        }))
    }

    async fn chats(&self) -> Result<Vec<ChatHead>> {
        let mut chats = self.hub.ask(Chats).await?;
        chats.retain(view::visible);
        Ok(chats)
    }

    async fn chat(&self, head: &ChatHead) -> Result<Value> {
        let request = Messages { chat: head.id.clone(), before: None, limit: PAGE };
        let mut messages = self.hub.ask(request).await?.messages;
        if let Some(live) = self.live.get(&head.id) {
            let live = Arc::new(live.clone());
            match messages.iter_mut().find(|m| m.id == live.id) {
                Some(old) => *old = live,
                None => messages.push(live),
            }
        }
        let asked = self.permissions.get(&head.id).map(Vec::as_slice).unwrap_or_default();
        let messages = messages
            .iter()
            .map(|m| {
                let mine: Vec<&Permission> =
                    asked.iter().filter(|(id, _)| *id == m.id).map(|(_, p)| p).collect();
                view::message(m, &mine)
            })
            .collect();
        Ok(view::chat(head, messages))
    }

    async fn state_event(&self, changed: &BTreeSet<String>) -> Result<Value> {
        let mut event = self.lite().await?;
        let heads = self.chats().await?;
        let mut chats = Vec::new();
        for head in heads.iter().filter(|h| changed.contains(&h.id)) {
            chats.push(self.chat(head).await?);
        }
        event["type"] = "state".into();
        event["partial"] = true.into();
        event["chatIds"] = heads.iter().map(|h| h.id.as_str()).collect();
        event["chats"] = chats.into();
        Ok(event)
    }

    async fn snapshot(&self) -> Result<Value> {
        let mut state = self.lite().await?;
        let mut chats = Vec::new();
        for head in self.chats().await? {
            chats.push(self.chat(&head).await?);
        }
        state["chats"] = chats.into();
        Ok(state)
    }
}

fn upsert<T>(list: &mut Vec<T>, item: T, same: impl Fn(&T) -> bool) {
    match list.iter_mut().find(|x| same(x)) {
        Some(old) => *old = item,
        None => list.push(item),
    }
}
