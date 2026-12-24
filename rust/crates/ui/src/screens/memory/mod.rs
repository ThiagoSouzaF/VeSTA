//! A memória compartilhada: a situação do servidor em cima e, embaixo, as notas, o perfil ou a consolidação.

mod consolidation;
mod editor;
mod note_list;
mod notes;
mod profile;
mod reader;
mod results;
mod status;

use gpui_kit::*;

use crate::kit::{column, heading, segmented};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Notes,
    Profile,
    Consolidation,
}

pub struct MemoryScreen {
    tab: Tab,
    status: Entity<status::Status>,
    body: AnyView,
}

impl MemoryScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tab = Tab::Notes;
        Self { tab, status: cx.new(status::Status::new), body: open(tab, window, cx) }
    }

    /// Só a aba aberta existe: trocar solta o que a outra carregou.
    fn show(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab != tab {
            (self.tab, self.body) = (tab, open(tab, window, cx));
            cx.notify();
        }
    }
}

fn open(tab: Tab, window: &mut Window, cx: &mut App) -> AnyView {
    match tab {
        Tab::Notes => cx.new(|cx| notes::NotesView::new(window, cx)).into(),
        Tab::Profile => cx.new(|cx| profile::ProfileView::new(window, cx)).into(),
        Tab::Consolidation => cx.new(|cx| consolidation::ConsolidationView::new(window, cx)).into(),
    }
}

impl Render for MemoryScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let tabs = [(Tab::Notes, "Notas"), (Tab::Profile, "Perfil"), (Tab::Consolidation, "Consolidação")];
        let tabs = segmented("memory-tab", &tabs, self.tab, cx, move |tab, window, cx| {
            this.update(cx, |this, cx| this.show(tab, window, cx));
        });
        let header = div()
            .child(heading(
                2,
                "Memória",
                "Vale a pena lembrar.",
                "O que uma IA aprende sobre você e seus projetos, as outras também sabem.",
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .mb_4()
                    .child(tabs)
                    .child(self.status.clone()),
            );
        column(header, self.body.clone())
    }
}
