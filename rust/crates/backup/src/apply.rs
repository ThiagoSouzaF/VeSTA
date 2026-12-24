//! Troca os dados pelos preparados, antes de o app abrir o banco. O que havia fica ao lado (`*.antes-de-restaurar`)
//! até a próxima restauração. Se o app cair no meio, rodar de novo termina o serviço sem perder a cópia.

use std::{fs, path::Path};

use anyhow::{Context, Result};
use serde_json::Value;
use vesta_contract::{backup::LastRestore, now};
use vesta_store::Store;

use crate::{
    archive::DB,
    config, files,
    restore::{PENDING, READY, Ready},
};

const BEFORE: &str = "antes-de-restaurar";

/// `true` quando uma restauração foi aplicada. Chame antes de abrir o store.
pub fn apply_pending(data_dir: &Path) -> Result<bool> {
    let dir = data_dir.join(PENDING);
    let Ok(ready) = fs::read(dir.join(READY)) else {
        files::remove_dir(&dir)?;
        return Ok(false);
    };
    let ready: Ready = serde_json::from_slice(&ready).context("A restauração pendente está ilegível")?;
    // Primeiro o banco: se ele não puder ser trocado, nada mais muda.
    if dir.join(DB).exists() {
        database(data_dir, &dir)?;
    }
    let mut errors = Vec::new();
    let mut attempt = |label: &str, result: Result<()>| {
        if let Err(e) = result {
            errors.push(format!("{label}: {e:#}"));
        }
    };
    for (staged, folder, label) in [
        ("anexos", "attachments", "anexos"),
        ("skills", "skills", "skills"),
        ("sistemas", "systems", "sistemas"),
        ("cenas-equipes", "team-scenes", "cenas das equipes"),
    ] {
        attempt(label, swap(&dir.join(staged), &data_dir.join(folder)));
    }
    attempt("memória", memory(&dir.join("memoria"), data_dir));
    let restored = LastRestore {
        at: now(),
        from: ready.from.display().to_string(),
        created_at: ready.created_at,
        errors,
    };
    let store = Store::open(&data_dir.join(DB))?;
    config::patch(&store, &serde_json::json!({ "lastRestore": restored }))?;
    files::remove_dir(&dir)?;
    Ok(true)
}

/// O banco do backup entra no lugar, mantendo o que é deste computador: o pareamento do celular e o backup.
fn database(data_dir: &Path, dir: &Path) -> Result<()> {
    let (current, incoming) = (data_dir.join(DB), dir.join(DB));
    let copy = data_dir.join(format!("vesta.{BEFORE}.db"));
    if current.exists() {
        remove(&copy)?;
        match Store::open(&current) {
            Ok(store) => {
                let new = Store::open(&incoming)?;
                if let Some(remote) = store.record::<Value>("remote")? {
                    new.save_record("remote", &remote)?;
                }
                if let Some(mine) = store.record::<Value>(config::RECORD)? {
                    config::patch(&new, &mine)?;
                }
                store.snapshot(&copy)?;
            }
            // Um banco estragado não impede a restauração, mas também é guardado.
            Err(_) => _ = fs::copy(&current, &copy).context("Não deu para guardar o banco atual")?,
        }
    }
    // O diário do banco antigo não pode ser aplicado sobre o novo.
    for suffix in ["-wal", "-shm"] {
        remove(&data_dir.join(format!("{DB}{suffix}")))?;
    }
    fs::rename(&incoming, &current).context("Não deu para colocar o banco restaurado no lugar")
}

fn remove(path: &Path) -> Result<()> {
    crate::secrets::remove(path).with_context(|| format!("Não deu para apagar {}", path.display()))
}

/// Coloca `staged` em `current`, guardando o que havia. Sem `staged`, a pasta atual fica.
fn swap(staged: &Path, current: &Path) -> Result<()> {
    if !staged.exists() {
        return Ok(());
    }
    if current.exists() {
        let mut before = current.as_os_str().to_owned();
        before.push(format!(".{BEFORE}"));
        let before = Path::new(&before);
        if before.is_dir() {
            files::remove_dir(before)?;
        } else {
            remove(before)?;
        }
        fs::rename(current, before).context("Não deu para guardar a pasta atual")?;
    }
    fs::rename(staged, current).context("Não deu para colocar a pasta restaurada no lugar")
}

/// Na memória só troca o que veio: a identidade do servidor e a fila de eventos deste computador ficam.
fn memory(staged: &Path, data_dir: &Path) -> Result<()> {
    if !staged.exists() {
        return Ok(());
    }
    let memory = data_dir.join("memory");
    let previous = data_dir.join(format!("memory.{BEFORE}"));
    fs::create_dir_all(&memory)?;
    // Só limpa a cópia anterior no começo, não ao retomar uma troca interrompida.
    let started = staged.join(".trocando");
    if !started.exists() {
        files::remove_dir(&previous)?;
        fs::create_dir_all(&previous)?;
        fs::write(&started, "")?;
    }
    for entry in fs::read_dir(staged)? {
        let name = entry?.file_name();
        if name == ".trocando" {
            continue;
        }
        for suffix in ["", "-wal", "-shm"] {
            let mut leaf = name.clone();
            leaf.push(suffix);
            if memory.join(&leaf).exists() {
                fs::rename(memory.join(&leaf), previous.join(&leaf)).context("A memória está em uso")?;
            }
        }
        fs::rename(staged.join(&name), memory.join(&name))?;
    }
    Ok(())
}
