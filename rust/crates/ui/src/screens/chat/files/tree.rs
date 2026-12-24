//! A árvore: cada pasta só é lida quando a pessoa abre.

use std::collections::{HashMap, HashSet};

use gpui_kit::{assets::IconName, prelude::FluentBuilder, *};
use vesta_contract::files::{Entry, ListDir, Listing, SearchFiles};

use super::Files;
use crate::{
    bridge::ask,
    format::size,
    kit::{hud, icon, pressable},
    theme::ActiveInk,
};

const ROW: f32 = 26.;

#[derive(Default)]
pub struct Tree {
    /// As pastas já lidas; a chave vazia é a raiz.
    dirs: HashMap<String, Listing>,
    expanded: HashSet<String>,
    /// O que a busca achou; `None` sem busca.
    found: Option<Vec<String>>,
}

#[derive(Clone)]
enum Row {
    Entry(Entry, usize),
    Found(String),
    Note(&'static str, usize),
}

impl Tree {
    pub fn no_project(&self) -> bool {
        self.dirs.get("").is_some_and(|root| root.no_project)
    }

    fn list(&self) -> Vec<Row> {
        if let Some(found) = &self.found {
            return found.iter().cloned().map(Row::Found).collect();
        }
        let mut rows = Vec::new();
        self.walk("", 0, &mut rows);
        rows
    }

    fn walk(&self, dir: &str, depth: usize, rows: &mut Vec<Row>) {
        let Some(listing) = self.dirs.get(dir) else { return rows.push(Row::Note("Abrindo…", depth)) };
        if listing.entries.is_empty() {
            rows.push(Row::Note("Pasta vazia", depth));
        }
        for entry in &listing.entries {
            rows.push(Row::Entry(entry.clone(), depth));
            if entry.dir && self.expanded.contains(&entry.path) {
                self.walk(&entry.path, depth + 1, rows);
            }
        }
        if listing.truncated {
            rows.push(Row::Note("Há mais itens: use o filtro", depth));
        }
    }
}

impl Files {
    pub(super) fn load(&mut self, dir: String, cx: &mut Context<Self>) {
        ask(ListDir { chat: self.chat.clone(), dir: dir.clone() }, cx, move |this, listing, cx| {
            this.tree.dirs.insert(dir, listing);
            cx.notify();
        });
    }

    /// Lê de novo o que está à vista.
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        let open: Vec<String> = self.tree.expanded.iter().cloned().chain([String::new()]).collect();
        self.tree.dirs.retain(|dir, _| open.contains(dir));
        for dir in open {
            self.load(dir, cx);
        }
    }

    pub(super) fn search(&mut self, query: String, cx: &mut Context<Self>) {
        if query.is_empty() {
            self.tree.found = None;
            return cx.notify();
        }
        ask(SearchFiles { chat: self.chat.clone(), query: query.clone() }, cx, move |this, found, cx| {
            // A resposta de uma busca antiga não vale mais.
            if this.filter.read(cx).value().trim() == query {
                this.tree.found = Some(found.paths);
                cx.notify();
            }
        });
    }

    fn toggle_dir(&mut self, path: String, cx: &mut Context<Self>) {
        if self.tree.expanded.remove(&path) {
            return cx.notify();
        }
        self.tree.expanded.insert(path.clone());
        self.load(path, cx);
        cx.notify();
    }

    pub(super) fn rows(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.tree.list();
        uniform_list(
            "files",
            rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                rows[range].iter().map(|row| this.row(row, cx)).collect::<Vec<_>>()
            }),
        )
        .size_full()
    }

    fn row(&self, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let ink = cx.ink();
        let indent = |depth: usize| px(10. + 14. * depth as f32);
        let (path, name, dir, depth, bytes, dim) = match row {
            Row::Note(text, depth) => {
                let note = div().h(px(ROW)).pl(indent(*depth)).text_sm().text_color(ink.faint).child(*text);
                return note.into_any_element();
            }
            Row::Found(path) => (path.clone(), path.clone(), false, 0, 0, false),
            Row::Entry(e, depth) => {
                (e.path.clone(), e.name.clone(), e.dir, *depth, e.size, e.heavy || e.blocked)
            }
        };
        let blocked = matches!(row, Row::Entry(e, _) if e.blocked);
        let open = dir && self.tree.expanded.contains(&path);
        let selected = self.file.as_ref().is_some_and(|f| f.read(cx).path == path);
        let symbol = match (dir, open) {
            (true, true) => IconName::ChevronDown,
            (true, false) => IconName::ChevronRight,
            _ => IconName::FileText,
        };
        pressable(SharedString::from(format!("file-{path}")), SharedString::from(name.clone()))
            .flex()
            .items_center()
            .gap_2()
            .h(px(ROW))
            .w_full()
            .pl(indent(depth))
            .pr_3()
            .text_sm()
            .text_color(if dim { ink.faint } else { ink.text })
            .when(selected, |d| d.bg(ink.ink).text_color(ink.paper))
            .when(!selected, |d| d.hover(|s| s.bg(ink.hover)))
            .child(icon(symbol).size(px(13.)))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .when(!dir && bytes > 0, |d| d.child(hud(size(bytes)).flex_none()))
            .when(!blocked, |d| {
                d.on_click(cx.listener(move |this, _, window, cx| {
                    if dir { this.toggle_dir(path.clone(), cx) } else { this.open(path.clone(), window, cx) }
                }))
            })
            .into_any_element()
    }
}
