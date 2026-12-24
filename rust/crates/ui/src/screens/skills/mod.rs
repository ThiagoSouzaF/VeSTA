//! As skills: a biblioteca que todas as IAs dividem, como trazer mais, o que espera revisão e os sistemas.

mod add;
mod bits;
mod cards;
mod detail;
mod drafts;
mod library;
mod native;
mod pick;
mod preview;
mod review;
mod systems;

use gpui_kit::*;
use vesta_contract::{Event, event::Domain, skills::Skills};

use crate::{
    bridge::{ask, listen},
    format::plural,
    kit::{button, column, heading, segmented},
    nav::{self, Route},
};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Library,
    Add,
    Drafts,
    Systems,
}

/// O que uma aba pede à tela: ir para outra.
pub enum Goto {
    /// A biblioteca, com uma skill aberta.
    Library(Option<String>),
    Add,
    /// Adicionar, já lendo um link.
    Github(String),
    Drafts,
}

pub struct SkillsScreen {
    tab: Tab,
    body: AnyView,
    _child: Subscription,
    drafts: usize,
}

impl SkillsScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        listen(cx, |this: &mut Self, event, cx| {
            if matches!(event, Event::Changed(Domain::Skills)) {
                this.count(cx);
            }
        });
        let library = cx.new(|cx| library::Library::new(None, window, cx));
        let (body, child) = Self::child(library, window, cx);
        let mut this = Self { tab: Tab::Library, body, _child: child, drafts: 0 };
        this.count(cx);
        this
    }

    fn count(&mut self, cx: &mut Context<Self>) {
        ask(Skills, cx, |this, overview, cx| {
            this.drafts = overview.drafts.len();
            cx.notify();
        });
    }

    fn child<T: Render + EventEmitter<Goto>>(
        view: Entity<T>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyView, Subscription) {
        let watch = cx.subscribe_in(&view, window, |this, _, to: &Goto, window, cx| {
            let tab = match to {
                Goto::Library(_) => Tab::Library,
                Goto::Add | Goto::Github(_) => Tab::Add,
                Goto::Drafts => Tab::Drafts,
            };
            this.open(tab, Some(to), window, cx);
        });
        (view.into(), watch)
    }

    /// Só a aba aberta existe: trocar solta o que a outra carregou.
    fn open(&mut self, tab: Tab, with: Option<&Goto>, window: &mut Window, cx: &mut Context<Self>) {
        let (body, child) = match tab {
            Tab::Library => {
                let selected = match with {
                    Some(Goto::Library(name)) => name.clone(),
                    _ => None,
                };
                let view = cx.new(|cx| library::Library::new(selected, window, cx));
                Self::child(view, window, cx)
            }
            Tab::Add => {
                let url = match with {
                    Some(Goto::Github(url)) => Some(url.clone()),
                    _ => None,
                };
                let view = cx.new(|cx| add::AddView::new(url, window, cx));
                Self::child(view, window, cx)
            }
            Tab::Drafts => {
                let view = cx.new(|cx| drafts::Drafts::new(window, cx));
                Self::child(view, window, cx)
            }
            Tab::Systems => {
                let view = cx.new(|cx| systems::SystemsView::new(window, cx));
                Self::child(view, window, cx)
            }
        };
        (self.tab, self.body, self._child) = (tab, body, child);
        cx.notify();
    }
}

impl Render for SkillsScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let tabs = [
            (Tab::Library, "Biblioteca"),
            (Tab::Add, "Adicionar"),
            (Tab::Drafts, "Rascunhos"),
            (Tab::Systems, "Sistemas"),
        ];
        let tabs = segmented("skills-tab", &tabs, self.tab, cx, move |tab, window, cx| {
            this.update(cx, |this, cx| this.open(tab, None, window, cx));
        });
        let waiting = (self.drafts > 0 && self.tab != Tab::Drafts).then(|| {
            let label = plural(self.drafts, "rascunho para revisar", "rascunhos para revisar");
            button("see-drafts", label, false, cx)
                .on_click(cx.listener(|this, _, window, cx| this.open(Tab::Drafts, None, window, cx)))
        });
        let auto = button("refine-auto", "Refino automático", false, cx)
            .on_click(|_, _, cx| nav::go(Route::RefineAuto, cx));
        let header = div()
            .child(heading(
                6,
                "Skills",
                "Todas as IAs sabem.",
                "Receitas de trabalho. Chame no chat com /nome, ou deixe a IA usar quando fizer sentido.",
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
                    .child(div().flex().gap_2().children(waiting).child(auto)),
            );
        column(header, self.body.clone())
    }
}
