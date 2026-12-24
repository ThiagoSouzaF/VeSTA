use std::sync::Arc;

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use vesta_contract::chat::{ChatHead, Message, Page};

use crate::Store;

impl Store {
    /// Todos os chats, do mais recente para o mais antigo, sem as mensagens.
    pub fn chats(&self) -> Result<Vec<ChatHead>> {
        let db = self.db();
        let mut query = db.prepare_cached("SELECT body FROM chats ORDER BY updated_at DESC")?;
        let rows = query.query_map([], |row| row.get::<_, String>(0))?;
        rows.map(|body| serde_json::from_str(&body?).context("Conversa ilegível")).collect()
    }

    pub fn chat(&self, id: &str) -> Result<ChatHead> {
        let body: Option<String> =
            self.db().query_row("SELECT body FROM chats WHERE id = ?1", [id], |row| row.get(0)).optional()?;
        serde_json::from_str(&body.context("Chat não encontrado")?).context("Conversa ilegível")
    }

    pub fn save_chat(&self, chat: &ChatHead) -> Result<()> {
        put_chat(&self.db(), chat)
    }

    /// Apaga o chat e as mensagens dele.
    pub fn delete_chat(&self, id: &str) -> Result<()> {
        self.db().execute("DELETE FROM chats WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Grava uma mensagem: nova vai para o fim, existente é atualizada no lugar.
    pub fn save_message(&self, chat: &str, message: &Message) -> Result<()> {
        put_message(&self.db(), chat, message)
    }

    /// As `limit` mensagens antes de `before` (ou as últimas).
    pub fn messages(&self, chat: &str, before: Option<i64>, limit: usize) -> Result<Page> {
        let db = self.db();
        let mut query = db.prepare_cached(
            "SELECT seq, body FROM messages WHERE chat = ?1 AND seq < ?2 ORDER BY seq DESC LIMIT ?3",
        )?;
        // Uma a mais só para saber se há página anterior.
        let ask = i64::try_from(limit)?.saturating_add(1);
        let mut rows = query
            .query_map(params![chat, before.unwrap_or(i64::MAX), ask], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let more = rows.len() > limit;
        rows.truncate(limit);
        let before = more.then(|| rows.last().map(|(seq, _)| *seq)).flatten();
        let messages = rows
            .iter()
            .rev()
            .map(|(_, body)| Ok(Arc::new(serde_json::from_str(body).context("Mensagem ilegível")?)))
            .collect::<Result<_>>()?;
        Ok(Page { messages, before })
    }

    /// Os chats em que o título ou alguma mensagem contém `text`, sem diferenciar maiúsculas.
    pub fn search_chats(&self, text: &str) -> Result<Vec<String>> {
        let escaped = text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
        let db = self.db();
        let mut query = db.prepare_cached(
            "SELECT id FROM chats c WHERE title LIKE ?1 ESCAPE '\\' OR EXISTS
                (SELECT 1 FROM messages m WHERE m.chat = c.id AND m.text LIKE ?1 ESCAPE '\\')
             ORDER BY updated_at DESC",
        )?;
        let rows = query.query_map([format!("%{escaped}%")], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// As mensagens que ficaram "respondendo" quando o app fechou no meio de um turno.
    pub fn interrupted(&self) -> Result<Vec<(String, Message)>> {
        let db = self.db();
        let mut query =
            db.prepare("SELECT chat, body FROM messages WHERE json_extract(body, '$.status') = 'running'")?;
        let rows = query.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
        rows.map(|row| {
            let (chat, body) = row?;
            Ok((chat, serde_json::from_str(&body).context("Mensagem ilegível")?))
        })
        .collect()
    }
}

pub(crate) fn put_chat(db: &Connection, chat: &ChatHead) -> Result<()> {
    db.prepare_cached(
        "INSERT INTO chats (id, title, updated_at, body) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (id) DO UPDATE SET title = excluded.title, updated_at = excluded.updated_at, body = excluded.body",
    )?
    .execute(params![chat.id, chat.title, chat.updated_at, serde_json::to_string(chat)?])?;
    Ok(())
}

/// Grava o chat, a não ser que o daqui seja mais novo.
pub(crate) fn put_chat_if_newer(db: &Connection, chat: &ChatHead) -> Result<()> {
    let here: Option<i64> = db
        .query_row("SELECT updated_at FROM chats WHERE id = ?1", [&chat.id], |row| row.get(0))
        .optional()?;
    if here.is_none_or(|here| here < chat.updated_at) { put_chat(db, chat) } else { Ok(()) }
}

/// Põe a mensagem no fim, se ela ainda não existe. Devolve quantas entraram.
pub(crate) fn add_message(db: &Connection, chat: &str, message: &Message) -> Result<usize> {
    let added = db
        .prepare_cached(
            "INSERT INTO messages (chat, id, text, body) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (chat, id) DO NOTHING",
        )?
        .execute(params![chat, message.id, message.text, serde_json::to_string(message)?])?;
    Ok(added)
}

pub(crate) fn put_message(db: &Connection, chat: &str, message: &Message) -> Result<()> {
    db.prepare_cached(
        "INSERT INTO messages (chat, id, text, body) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (chat, id) DO UPDATE SET text = excluded.text, body = excluded.body",
    )?
    .execute(params![chat, message.id, message.text, serde_json::to_string(message)?])?;
    Ok(())
}
