//! Traz os dados do VeSTA em Electron (`vesta.json`) para o SQLite. O arquivo antigo é só lido: a versão anterior
//! continua funcionando com ele.

use std::{
    fs::{File, Metadata},
    io::{self, BufReader},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use serde_json::{Map, Value};
use vesta_contract::{
    ai::Provider,
    chat::{ChatHead, Message},
    new_id,
};

use crate::{Store, chats, put_doc, put_record};

/// Quando o arquivo antigo tinha sido gravado da última vez que foi lido aqui (ms). As primeiras versões guardavam `true`.
const MARK: &str = "imported";
/// Coleções do arquivo antigo que viram itens de `docs`.
const COLLECTIONS: [&str; 6] = ["projects", "quests", "agents", "teams", "places", "memories"];
/// A única versão que sai do arquivo sem passar pelas migrações do app antigo.
const VERSION: i64 = 6;

#[derive(Debug, Default, PartialEq)]
pub struct Imported {
    pub chats: usize,
    pub messages: usize,
    pub items: usize,
    /// O que não deu para ler, para mostrar à pessoa em vez de sumir calado.
    pub skipped: Vec<String>,
}

/// Importa tudo na primeira vez. Depois, se a pessoa voltou a usar o app antigo, traz só o que é novo nele.
/// `None`: não há nada a trazer.
pub fn import(store: &Store, legacy: &Path) -> Result<Option<Imported>> {
    let Ok(meta) = legacy.metadata() else { return Ok(None) };
    let saved = millis(meta.modified()?);
    let seen = match store.record::<Value>(MARK)? {
        None => None,
        Some(mark) => Some(mark.as_i64().map_or_else(|| born(legacy), Ok)?),
    };
    if seen.is_some_and(|seen| saved <= seen) {
        return Ok(None);
    }
    let file = BufReader::new(File::open(legacy)?);
    let mut state: Map<String, Value> =
        serde_json::from_reader(file).context("O arquivo do VeSTA antigo não pôde ser lido")?;
    let version = state.remove("version").and_then(|v| v.as_i64()).unwrap_or(1);
    if version != VERSION {
        bail!("Abra o VeSTA 0.41 uma vez para atualizar os dados antes de importar (versão {version}).");
    }

    state.values_mut().for_each(tidy);

    let mut db = store.db();
    let tx = db.transaction()?;
    let mut done = Imported::default();
    import_chats(&tx, state.remove("chats"), seen, &mut done)?;
    for kind in COLLECTIONS {
        for item in list(state.remove(kind)) {
            let id = item.get("id").and_then(Value::as_str).map_or_else(new_id, str::to_owned);
            if seen.is_some_and(|seen| !after(&item, "createdAt", seen)) {
                continue;
            }
            put_doc(&tx, kind, &id, &item)?;
            done.items += 1;
        }
    }
    // Preferências e uso já são daqui depois da primeira vez.
    if seen.is_none() {
        for (key, value) in &state {
            put_record(&tx, key, value)?;
        }
    }
    put_record(&tx, MARK, &saved)?;
    tx.commit()?;
    Ok(Some(done))
}

fn millis(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |t| t.as_millis() as i64)
}

/// Quando o banco ao lado foi criado: a primeira importação foi logo depois.
fn born(legacy: &Path) -> io::Result<i64> {
    legacy.with_file_name("vesta.db").metadata().and_then(|m: Metadata| m.created()).map(millis)
}

fn after(item: &Value, key: &str, seen: i64) -> bool {
    item.get(key).and_then(Value::as_f64).is_some_and(|at| at > seen as f64)
}

/// `seen`: só as conversas mexidas depois disso. Uma que já existe aqui ganha as mensagens que faltam, no fim.
fn import_chats(tx: &Connection, chats: Option<Value>, seen: Option<i64>, done: &mut Imported) -> Result<()> {
    for mut chat in list(chats) {
        if seen.is_some_and(|seen| !after(&chat, "updatedAt", seen)) {
            continue;
        }
        let messages = list(chat.as_object_mut().and_then(|c| c.remove("messages")));
        let name = chat.get("title").and_then(Value::as_str).unwrap_or("sem título").to_owned();
        let head: ChatHead = match serde_json::from_value(chat) {
            Ok(head) => head,
            Err(e) => {
                done.skipped.push(format!("Conversa \"{name}\": {e}"));
                continue;
            }
        };
        chats::put_chat_if_newer(tx, &head)?;
        done.chats += 1;
        for message in messages {
            match serde_json::from_value::<Message>(message) {
                Ok(message) => done.messages += chats::add_message(tx, &head.id, &message)?,
                Err(e) => done.skipped.push(format!("Mensagem de \"{name}\": {e}")),
            }
        }
    }
    Ok(())
}

fn list(value: Option<Value>) -> Vec<Value> {
    match value {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    }
}

/// IAs que saíram do VeSTA, mas ainda aparecem em dados antigos.
const REMOVED: [&str; 1] = ["gemini"];

/// O app antigo gravava `null` onde aqui vale o padrão, e dados antigos citam IAs que saíram do VeSTA.
fn tidy(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.retain(|key, v| {
                !v.is_null() && !(key == "provider" && !is_known(v)) && !REMOVED.contains(&key.as_str())
            });
            fields.values_mut().for_each(tidy);
        }
        Value::Array(items) => items.iter_mut().for_each(tidy),
        _ => {}
    }
}

fn is_known(provider: &Value) -> bool {
    Provider::ALL.iter().any(|p| provider == p.id())
}
