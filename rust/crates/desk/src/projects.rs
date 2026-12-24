use std::path::Path;

use anyhow::{Context, Result, bail};
use vesta_contract::{
    Event,
    event::Domain,
    new_id, now,
    project::{AddProject, Project, Projects},
};
use vesta_hub::Hub;
use vesta_store::Store;

const KIND: &str = "projects";

pub fn mount(hub: &Hub, store: &Store) {
    let s = store.clone();
    hub.serve(move |_: Projects| {
        let store = s.clone();
        async move { store.docs(KIND) }
    });
    let (s, h) = (store.clone(), hub.clone());
    hub.serve(move |request: AddProject| {
        let (store, hub) = (s.clone(), h.clone());
        async move { add(&store, &hub, &request.path) }
    });
}

fn add(store: &Store, hub: &Hub, path: &str) -> Result<Project> {
    let dir = std::fs::canonicalize(path).with_context(|| format!("A pasta {path} não existe"))?;
    if !dir.is_dir() {
        bail!("{path} não é uma pasta");
    }
    let path = plain(&dir);
    let known: Vec<Project> = store.docs(KIND)?;
    if let Some(project) = known.into_iter().find(|p| p.path.to_lowercase() == path.to_lowercase()) {
        return Ok(project);
    }
    let name = dir.file_name().map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
    let project = Project { id: new_id(), name, path, created_at: now(), ..Default::default() };
    store.save_doc(KIND, &project.id, &project)?;
    hub.emit(Event::Changed(Domain::Projects));
    Ok(project)
}

/// `canonicalize` devolve `\\?\C:\...`, que as IAs e a pessoa não esperam ver.
fn plain(path: &Path) -> String {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
    }
}
