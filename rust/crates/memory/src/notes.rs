//! A tela Memória: as notas que o VeSTA conhece e o perfil de preferências.

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use serde_json::{Value, json};
use vesta_contract::{
    memory::{Note, NoteKind, Notes, Origin, ProfileEntry, SaveNote, SaveProfile},
    new_id, now,
    redact::redact,
};

use crate::{
    Memory,
    protocol::scope,
    text::{head, one_line, slug},
};

pub const NOTES: &str = "memories";
const META: &str = "profileMeta";

pub fn all(memory: &Memory) -> Result<Vec<Note>> {
    memory.store.docs(NOTES)
}

pub fn list(memory: &Memory, filter: Notes) -> Result<Vec<Note>> {
    let mut notes = all(memory)?;
    if let Some(project) = filter.project {
        notes.retain(|n| n.project_id == project);
    }
    notes.sort_by_key(|n| std::cmp::Reverse(n.updated_at.max(n.created_at)));
    Ok(notes)
}

pub fn read(memory: &Memory, id: &str) -> Result<Note> {
    match memory.store.doc(NOTES, id)? {
        Some(note) => Ok(note),
        None => bail!("Nota não encontrada"),
    }
}

/// Onde a página mora no servidor: preferências valem para todos, o resto é do projeto.
fn place(note_kind: NoteKind, project: Option<&str>) -> Value {
    match note_kind {
        NoteKind::Preference => json!({ "scope": "profile" }),
        _ => scope(project),
    }
}

/// Grava a página no servidor; `tags` sempre leva `vesta`.
pub async fn write_page(memory: &Memory, mut args: Value, path: &str, title: &str, body: &str) -> Result<()> {
    args["path"] = json!(path);
    args["body"] = json!(format!("# {}\n\n{}", one_line(title), redact(body)));
    memory.client.call("memory_write_page", args).await?;
    Ok(())
}

pub async fn delete_page(memory: &Memory, mut args: Value, path: &str) -> Result<()> {
    args["path"] = json!(path);
    memory.client.call("memory_delete_page", args).await?;
    Ok(())
}

pub async fn save(memory: &Memory, input: SaveNote) -> Result<Note> {
    let existing: Option<Note> = match &input.id {
        Some(id) => memory.store.doc(NOTES, id)?,
        None => None,
    };
    let note = existing.unwrap_or_else(|| {
        let id = new_id();
        let kind = match input.kind {
            NoteKind::Preference => NoteKind::Preference,
            _ => NoteKind::Note,
        };
        let folder = if kind == NoteKind::Preference { "preferences" } else { "notas" };
        let path = format!("{folder}/{id}.md");
        Note { id, path, kind, project_id: input.project, created_at: now(), ..Default::default() }
    });
    let note = Note {
        title: head(&input.title, 120).trim().to_owned(),
        body: redact(&head(&input.body, 30000)),
        updated_at: now(),
        ..note
    };
    if note.title.is_empty() || note.body.trim().is_empty() {
        bail!("Preencha título e conteúdo");
    }
    if note.project_id.is_some() && memory.project(note.project_id.as_deref())?.is_none() {
        bail!("Projeto inválido");
    }
    let mut args = place(note.kind, note.project_id.as_deref());
    args["tier"] = json!(if note.kind == NoteKind::Session { "episodic" } else { "semantic" });
    args["tags"] = json!(["vesta", note.kind]);
    write_page(memory, args, &note.path, &note.title, &note.body).await?;
    memory.store.save_doc(NOTES, &note.id, &note)?;
    memory.changed();
    Ok(note)
}

pub async fn delete(memory: &Memory, id: &str) -> Result<()> {
    let Some(note) = memory.store.doc::<Note>(NOTES, id)? else { return Ok(()) };
    delete_page(memory, place(note.kind, note.project_id.as_deref()), &note.path).await?;
    memory.store.delete_doc(NOTES, id)?;
    memory.changed();
    Ok(())
}

pub async fn profile(memory: &Memory) -> Result<Vec<ProfileEntry>> {
    let meta: BTreeMap<String, Origin> = memory.record(META).unwrap_or_default();
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let entries = memory.client.profile().await?;
    Ok(entries
        .iter()
        .map(|e| {
            let path = text(&e["path"]);
            ProfileEntry {
                origin: meta.get(&path).cloned(),
                category: text(&e["category"]),
                statement: text(&e["statement"]),
                applies_to: e["applies_to"].as_array().into_iter().flatten().map(text).collect(),
                path,
            }
        })
        .collect())
}

pub async fn save_profile(memory: &Memory, input: SaveProfile) -> Result<Vec<ProfileEntry>> {
    let statement = head(&input.statement, 2000).trim().to_owned();
    if statement.is_empty() {
        bail!("Escreva a preferência");
    }
    let subject = if input.subject.is_empty() { &statement } else { &input.subject };
    let subject = head(subject, 80);
    let file = match input.path.filter(|p| !p.is_empty()) {
        Some(path) => path.strip_prefix("profile/").unwrap_or(&path).to_owned(),
        None => format!("{}/{}.md", slug(&input.category, 60, "habits"), slug(&subject, 60, "geral")),
    };
    let args = json!({ "scope": "profile", "tier": "semantic", "tags": ["vesta", "preferencia"] });
    write_page(memory, args, &file, &subject, &statement).await?;
    memory.update(META, |meta: &mut BTreeMap<String, Origin>| {
        let origin = Origin { provider: "user".into(), chat_title: "Tela Memória".into(), at: now() };
        meta.insert(format!("profile/{file}"), origin);
    })?;
    memory.changed();
    profile(memory).await
}

pub async fn delete_profile(memory: &Memory, path: &str) -> Result<()> {
    let file = path.strip_prefix("profile/").unwrap_or(path);
    delete_page(memory, json!({ "scope": "profile" }), file).await?;
    memory.update(META, |meta: &mut BTreeMap<String, Origin>| {
        meta.remove(&format!("profile/{file}"));
    })?;
    memory.changed();
    Ok(())
}
