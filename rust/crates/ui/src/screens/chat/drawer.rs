//! A lista de conversas, com busca no que foi escrito.

use std::{collections::HashSet, time::Duration};

use gpui_kit::{
    TestSupportExt,
    assets::IconName,
    component::{
        input::{Escape, Input, InputEvent, InputState},
        menu::ContextMenuExt,
    },
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    Event,
    chat::{ChatHead, Chats, Running, SearchChats},
    project::{Project, Projects},
};

use super::chat_menu::{self, Renaming};
use crate::{
    bridge::{ask, listen},
    format::when,
    kit::{button, hud, icon},
    nav::{self, Route},
    theme::ActiveInk,
};

const ROW: f32 = 56.;
/// Espera a pessoa parar de digitar antes de procurar nas mensagens.
const PAUSE: Duration = Duration::from_millis(180);

pub struct Drawer {
    active: Option<String>,
    project: Option<String>,
    chats: Vec<ChatHead>,
    projects: Vec<Project>,
    running: HashSet<String>,
    search: Entity<InputState>,
    /// Os chats em que a busca achou algo; `None` quando não há busca.
    found: Option<HashSet<String>>,
    searching: Option<Task<()>>,
    pub(super) renaming: Option<Renaming>,
    _watch: Subscription,
}

impl Drawer {
    pub fn new(
        active: Option<String>,
        project: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Buscar conversas"));
        let watch = cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.search_later(cx);
            }
        });
        listen(cx, Self::on_event);
        ask(Projects, cx, |this: &mut Self, projects, cx| (this.projects = projects, cx.notify()).1);
        ask(Running, cx, |this, running, cx| {
            this.running = running.into_iter().collect();
            cx.notify();
        });
        ask(Chats, cx, |this, chats, cx| {
            this.chats = chats.into_iter().filter(ChatHead::is_listed).collect();
            // Dentro de um chat, a gaveta mostra as conversas do projeto dele.
            if let Some(chat) = this.chats.iter().find(|c| Some(&c.id) == this.active.as_ref()) {
                this.project = chat.project_id.clone();
            }
            cx.notify();
        });
        Self {
            active,
            project,
            chats: Vec::new(),
            projects: Vec::new(),
            running: HashSet::new(),
            search,
            found: None,
            searching: None,
            renaming: None,
            _watch: watch,
        }
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::ChatChanged(chat) if chat.is_listed() => {
                self.chats.retain(|c| c.id != chat.id);
                let at = self.chats.partition_point(|c| c.updated_at > chat.updated_at);
                self.chats.insert(at, chat);
            }
            Event::ChatRemoved { chat } => {
                self.chats.retain(|c| c.id != chat);
                if self.active.as_ref() == Some(&chat) {
                    nav::replace(Route::Chat { chat: None, project: self.project.clone() }, cx);
                }
            }
            Event::TurnStarted { chat } => drop(self.running.insert(chat)),
            Event::TurnEnded { chat, .. } => drop(self.running.remove(&chat)),
            _ => return,
        }
        cx.notify();
    }

    fn search_later(&mut self, cx: &mut Context<Self>) {
        let text = self.search.read(cx).value().trim().to_owned();
        if text.is_empty() {
            (self.found, self.searching) = (None, None);
            return cx.notify();
        }
        self.searching = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = this.update(cx, |_, cx| {
                ask(SearchChats(text.clone()), cx, move |this: &mut Self, found, cx| {
                    // A resposta de uma busca antiga não vale mais.
                    if this.search.read(cx).value().trim() == text {
                        this.found = Some(found.into_iter().collect());
                        cx.notify();
                    }
                });
            });
        }));
    }

    /// Uma busca olha todos os projetos; sem ela, só o atual.
    fn visible(&self) -> Vec<ChatHead> {
        let show = |chat: &&ChatHead| match &self.found {
            Some(found) => found.contains(&chat.id),
            None => chat.project_id == self.project,
        };
        self.chats.iter().filter(show).cloned().collect()
    }

    fn row(&self, chat: &ChatHead, cx: &Context<Self>) -> AnyElement {
        let ink = cx.ink();
        if let Some(renaming) = self.renaming.as_ref().filter(|r| r.chat == chat.id) {
            return div()
                .h(px(ROW))
                .w_full()
                .px_2()
                .flex()
                .items_center()
                .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                    this.renaming = None;
                    cx.notify();
                }))
                .child(div().w_full().child(renaming.field()))
                .into_any_element();
        }
        let active = self.active.as_ref() == Some(&chat.id);
        let running = self.running.contains(&chat.id);
        let open = chat.id.clone();
        let (head, projects, drawer) = (chat.clone(), self.projects.clone(), cx.entity());
        div()
            .id(SharedString::from(format!("chat-{}", chat.id)))
            .role(Role::Button)
            .aria_label(chat.title.clone())
            .test_support()
            .h(px(ROW))
            .w_full()
            .px_3()
            .py_2()
            .cursor_pointer()
            .border_l_2()
            .border_color(if active { ink.ink } else { ink.panel })
            .when(active, |d| d.bg(ink.hover))
            .hover(|s| s.bg(ink.hover))
            .child(
                div()
                    .truncate()
                    .text_color(if active { ink.ink } else { ink.text })
                    .font_weight(FontWeight::MEDIUM)
                    .child(chat.title.clone()),
            )
            .child(
                div().flex().justify_between().text_color(ink.faint).child(hud(chat.provider.name())).child(
                    if running {
                        hud("rodando").px_1().bg(ink.ink).text_color(ink.paper)
                    } else {
                        hud(when(chat.updated_at))
                    },
                ),
            )
            .on_click(move |_, _, cx| nav::go(Route::Chat { chat: Some(open.clone()), project: None }, cx))
            .context_menu(move |menu, _, _| chat_menu::menu(menu, &head, &projects, &drawer))
            .into_any_element()
    }
}

impl Render for Drawer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let visible = self.visible();
        let title = match (&self.found, &self.project) {
            (Some(_), _) => "Resultados".to_owned(),
            (None, None) => "Espaço pessoal".into(),
            (None, Some(id)) => {
                self.projects.iter().find(|p| p.id == *id).map(|p| p.name.clone()).unwrap_or_default()
            }
        };
        let project = self.project.clone();
        let count = visible.len();
        let rows = uniform_list(
            "chats",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                visible[range].iter().map(|chat| this.row(chat, cx)).collect::<Vec<_>>()
            }),
        );
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(264.))
            .h_full()
            .bg(ink.panel)
            .border_r_1()
            .border_color(ink.border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_3()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_color(ink.muted)
                            .child(hud(format!("// {title}")).truncate().font_weight(FontWeight::BOLD))
                            .child(hud(format!("{count:02}"))),
                    )
                    .child(button("new-chat", "Novo chat", true, cx).on_click(move |_, _, cx| {
                        nav::go(Route::Chat { chat: None, project: project.clone() }, cx)
                    }))
                    .child(Input::new(&self.search).id("search-chats").prefix(icon(IconName::Search))),
            )
            .child(div().flex_1().min_h_0().child(rows.size_full()))
    }
}
