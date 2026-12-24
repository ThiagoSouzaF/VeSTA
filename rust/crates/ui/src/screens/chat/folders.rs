//! As conversas separadas por projeto: que linhas a gaveta mostra e quais pastas estão recolhidas.

use std::collections::HashSet;

use gpui_kit::{component::VirtualListScrollHandle, *};
use serde_json::json;
use vesta_contract::{
    chat::ChatHead,
    project::Project,
    settings::{GetSettings, SaveSettings, Settings},
};

use super::drawer::Drawer;
use crate::bridge::{ask, tell};

/// Onde as pastas recolhidas ficam nas preferências.
const KEY: &str = "collapsedProjects";
/// O nome do Espaço pessoal entre as pastas recolhidas.
const PERSONAL: &str = "personal";

/// Uma linha da gaveta.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Folder { project: Option<String>, name: String, chats: usize, open: bool },
    Chat(usize),
    Empty { project: Option<String> },
}

fn key(project: Option<&str>) -> &str {
    project.unwrap_or(PERSONAL)
}

/// O Espaço pessoal primeiro, depois os projetos na ordem em que entraram. Numa busca (`found`), toda pasta com algo
/// achado fica aberta e as outras saem.
pub fn rows(
    chats: &[ChatHead],
    projects: &[Project],
    collapsed: &HashSet<String>,
    found: Option<&HashSet<String>>,
) -> Vec<Row> {
    let mut rows = Vec::new();
    let known = |id: &Option<String>| id.as_ref().filter(|id| projects.iter().any(|p| p.id == **id)).cloned();
    let folders = std::iter::once((None, "Espaço pessoal"))
        .chain(projects.iter().map(|p| (Some(p.id.clone()), p.name.as_str())));
    for (project, name) in folders {
        let inside: Vec<usize> = (0..chats.len())
            .filter(|i| known(&chats[*i].project_id) == project)
            .filter(|i| found.is_none_or(|f| f.contains(&chats[*i].id)))
            .collect();
        if found.is_some() && inside.is_empty() {
            continue;
        }
        let open = found.is_some() || !collapsed.contains(key(project.as_deref()));
        rows.push(Row::Folder { project: project.clone(), name: name.into(), chats: inside.len(), open });
        if open && inside.is_empty() {
            rows.push(Row::Empty { project });
        } else if open {
            rows.extend(inside.into_iter().map(Row::Chat));
        }
    }
    rows
}

/// Continua igual ao trocar de conversa, que abre uma gaveta nova.
pub struct Folders {
    /// `None` enquanto as preferências não foram lidas.
    collapsed: Option<HashSet<String>>,
    pub scroll: VirtualListScrollHandle,
}
impl Global for Folders {}

impl Default for Folders {
    fn default() -> Self {
        Self { collapsed: None, scroll: VirtualListScrollHandle::new() }
    }
}

pub fn load(cx: &mut Context<Drawer>) {
    if cx.default_global::<Folders>().collapsed.is_some() {
        return;
    }
    ask(GetSettings, cx, |_, settings: Settings, cx| {
        let saved = settings.extra.get(KEY).and_then(|v| serde_json::from_value(v.clone()).ok());
        cx.default_global::<Folders>().collapsed = Some(saved.unwrap_or_default());
        cx.notify();
    });
}

pub fn collapsed(cx: &App) -> HashSet<String> {
    cx.try_global::<Folders>().and_then(|f| f.collapsed.clone()).unwrap_or_default()
}

pub fn toggle(project: Option<&str>, cx: &mut Context<Drawer>) {
    let mut now = collapsed(cx);
    let key = key(project);
    if !now.remove(key) {
        now.insert(key.into());
    }
    save(now, cx);
}

pub fn all_collapsed(projects: &[Project], cx: &App) -> bool {
    let now = collapsed(cx);
    now.contains(PERSONAL) && projects.iter().all(|p| now.contains(&p.id))
}

/// Recolhe todas as pastas, ou abre todas quando já estão recolhidas.
pub fn toggle_all(projects: &[Project], cx: &mut Context<Drawer>) {
    let all = projects.iter().map(|p| p.id.clone()).chain([PERSONAL.to_owned()]);
    save(if all_collapsed(projects, cx) { HashSet::new() } else { all.collect() }, cx);
}

fn save(now: HashSet<String>, cx: &mut Context<Drawer>) {
    let mut list: Vec<String> = now.iter().cloned().collect();
    list.sort();
    cx.default_global::<Folders>().collapsed = Some(now);
    ask(GetSettings, cx, move |_, mut settings: Settings, cx| {
        settings.extra.insert(KEY.into(), json!(list));
        tell(SaveSettings(settings), cx);
    });
    cx.notify();
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use vesta_contract::{chat::ChatHead, project::Project};

    use super::{Row, rows};

    fn chat(id: &str, project: Option<&str>) -> ChatHead {
        ChatHead { id: id.into(), project_id: project.map(Into::into), ..Default::default() }
    }
    fn folder(project: Option<&str>, name: &str, chats: usize, open: bool) -> Row {
        Row::Folder { project: project.map(Into::into), name: name.into(), chats, open }
    }

    #[test]
    fn chats_go_under_their_project_and_a_search_opens_only_what_it_found() {
        let project = |id: &str| Project { id: id.into(), name: id.to_uppercase(), ..Default::default() };
        let projects = [project("a"), project("b"), project("c")];
        // O projeto "x" foi removido: a conversa dele não pode sumir.
        let chats = [chat("1", Some("a")), chat("2", None), chat("3", Some("x")), chat("4", Some("b"))];
        let collapsed = HashSet::from(["b".to_owned()]);
        assert_eq!(
            rows(&chats, &projects, &collapsed, None),
            [
                folder(None, "Espaço pessoal", 2, true),
                Row::Chat(1),
                Row::Chat(2),
                folder(Some("a"), "A", 1, true),
                Row::Chat(0),
                folder(Some("b"), "B", 1, false),
                folder(Some("c"), "C", 0, true),
                Row::Empty { project: Some("c".into()) },
            ]
        );
        let found = HashSet::from(["4".to_owned()]);
        assert_eq!(
            rows(&chats, &projects, &collapsed, Some(&found)),
            [folder(Some("b"), "B", 1, true), Row::Chat(3)]
        );
    }
}
