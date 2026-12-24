//! Os dados do VeSTA em SQLite. Cada gravação toca só o que mudou: uma mensagem, um chat, uma preferência.

mod chats;
mod import;

use std::{
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Serialize, de::DeserializeOwned};

pub use import::{Imported, import};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS chats (
    id TEXT PRIMARY KEY, title TEXT NOT NULL, updated_at INTEGER NOT NULL, body TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS messages (
    seq INTEGER PRIMARY KEY, chat TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
    id TEXT NOT NULL, text TEXT NOT NULL, body TEXT NOT NULL, UNIQUE (chat, id));
CREATE INDEX IF NOT EXISTS messages_of_chat ON messages (chat, seq);
CREATE TABLE IF NOT EXISTS docs (
    seq INTEGER PRIMARY KEY, kind TEXT NOT NULL, id TEXT NOT NULL, body TEXT NOT NULL, UNIQUE (kind, id));
CREATE TABLE IF NOT EXISTS records (key TEXT PRIMARY KEY, body TEXT NOT NULL);
";

#[derive(Clone)]
pub struct Store(Arc<Mutex<Connection>>);

impl Store {
    pub fn open(file: &Path) -> Result<Self> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let db = Connection::open(file).with_context(|| format!("Não deu para abrir {}", file.display()))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        db.pragma_update(None, "foreign_keys", "ON")?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.execute_batch(SCHEMA)?;
        Ok(Self(Arc::new(Mutex::new(db))))
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        // Um pânico no meio de uma leitura não invalida a conexão: o SQLite desfaz a transação aberta.
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Um registro único: preferências, uso, backup...
    /// Um registro que não dá mais para ler não impede o VeSTA de abrir: vai para `<key>.ilegivel` e vale o padrão.
    pub fn record<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let body: Option<String> = self
            .db()
            .query_row("SELECT body FROM records WHERE key = ?1", [key], |row| row.get(0))
            .optional()?;
        let Some(body) = body else { return Ok(None) };
        match serde_json::from_str(&body) {
            Ok(value) => Ok(Some(value)),
            Err(error) => {
                eprintln!("Registro ilegível: {key}: {error}");
                let aside = format!("{key}.ilegivel");
                self.db().execute("UPDATE OR REPLACE records SET key = ?1 WHERE key = ?2", [&aside, key])?;
                Ok(None)
            }
        }
    }

    pub fn save_record<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        put_record(&self.db(), key, value)
    }

    /// Uma cópia consistente do banco em `to` (que ainda não pode existir), mesmo com o app gravando.
    pub fn snapshot(&self, to: &Path) -> Result<()> {
        let target = to.to_str().context("Caminho inválido para a cópia do banco")?;
        self.db()
            .execute("VACUUM INTO ?1", [target])
            .with_context(|| format!("Não deu para copiar o banco para {target}"))?;
        Ok(())
    }

    /// Os itens de uma coleção (projetos, quests, agents...), na ordem em que entraram.
    /// Um item ilegível fica no banco e fora da lista: os outros continuam aparecendo.
    pub fn docs<T: DeserializeOwned>(&self, kind: &str) -> Result<Vec<T>> {
        let db = self.db();
        let mut query = db.prepare_cached("SELECT body FROM docs WHERE kind = ?1 ORDER BY seq")?;
        let rows = query.query_map([kind], |row| row.get::<_, String>(0))?;
        let mut items = Vec::new();
        for body in rows {
            match serde_json::from_str(&body?) {
                Ok(item) => items.push(item),
                Err(error) => eprintln!("Item ilegível em {kind}: {error}"),
            }
        }
        Ok(items)
    }

    pub fn doc<T: DeserializeOwned>(&self, kind: &str, id: &str) -> Result<Option<T>> {
        let body: Option<String> = self
            .db()
            .query_row("SELECT body FROM docs WHERE kind = ?1 AND id = ?2", [kind, id], |row| row.get(0))
            .optional()?;
        body.map(|b| serde_json::from_str(&b).with_context(|| format!("Item ilegível: {kind}/{id}")))
            .transpose()
    }

    pub fn save_doc<T: Serialize>(&self, kind: &str, id: &str, value: &T) -> Result<()> {
        put_doc(&self.db(), kind, id, value)
    }

    pub fn delete_doc(&self, kind: &str, id: &str) -> Result<()> {
        self.db().execute("DELETE FROM docs WHERE kind = ?1 AND id = ?2", [kind, id])?;
        Ok(())
    }
}

fn put_record<T: Serialize>(db: &Connection, key: &str, value: &T) -> Result<()> {
    db.prepare_cached(
        "INSERT INTO records (key, body) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET body = excluded.body",
    )?
    .execute(params![key, serde_json::to_string(value)?])?;
    Ok(())
}

fn put_doc<T: Serialize>(db: &Connection, kind: &str, id: &str, value: &T) -> Result<()> {
    db.prepare_cached(
        "INSERT INTO docs (kind, id, body) VALUES (?1, ?2, ?3)
         ON CONFLICT (kind, id) DO UPDATE SET body = excluded.body",
    )?
    .execute(params![kind, id, serde_json::to_string(value)?])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_opens_with_what_was_saved_and_does_not_follow_later_writes() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("vesta.db")).unwrap();
        store.save_record("uso", &1).unwrap();
        let copy = dir.path().join("cópia.db");
        store.snapshot(&copy).unwrap();
        store.save_record("uso", &2).unwrap();
        assert_eq!(Store::open(&copy).unwrap().record::<i32>("uso").unwrap(), Some(1));
        assert!(store.snapshot(&copy).is_err(), "nunca escreve por cima de um arquivo");
    }
}
