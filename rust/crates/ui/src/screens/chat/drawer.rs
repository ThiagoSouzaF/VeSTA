//! As conversas por projeto, com busca no que foi escrito.

use std::{collections::HashSet, ops::Range, rc::Rc, time::Duration};

use gpui_kit::{
    TestSupportExt,
    assets::IconName,
    component::{
        input::{Escape, Input, InputEvent, InputState},
        menu::ContextMenuExt,
        scroll::ScrollableElement,
        v_virtual_list,
    },
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    Event,
    chat::{ChatHead, Chats, MoveChat, Running, SearchChats},
    project::{Project, Projects},
};

use super::{
    chat_menu::{self, Renaming},
    folders::{self, Folders, Row},
};
use crate::{
    bridge::{ask, listen, tell},
    format::when,
    kit::{button, hud, icon, icon_button, pressable},
    nav::{self, Route},
    theme::ActiveInk,
};

const ROW: f32 = 56.;
const FOLDER: f32 = 36.;
/// Espera a pessoa parar de digitar antes de procurar nas mensagens.
const PAUSE: Duration = Duration::from_millis(180);

/// Uma conversa sendo arrastada para outro projeto.
#[derive(Clone)]
struct Dragged {
    chat: String,
    title: SharedString,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        div()
            .max_w(px(240.))
            .px_3()
            .py_1()
            .bg(ink.ink)
            .text_color(ink.paper)
            .truncate()
            .child(self.title.clone())
    }
}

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
        folders::load(cx);
        ask(Projects, cx, |this: &mut Self, projects, cx| (this.projects = projects, cx.notify()).1);
        ask(Running, cx, |this, running, cx| {
            this.running = running.into_iter().collect();
            cx.notify();
        });
        ask(Chats, cx, |this, chats, cx| {
            this.chats = chats.into_iter().filter(ChatHead::is_listed).collect();
            // Dentro de um chat, o projeto atual é o dele.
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

    fn draw(&self, row: &Row, cx: &Context<Self>) -> AnyElement {
        match row {
            Row::Folder { project, name, chats, open } => {
                self.folder(project.clone(), name, *chats, *open, cx).into_any_element()
            }
            Row::Chat(index) => self.row(&self.chats[*index], cx),
            Row::Empty { project } => {
                let project = project.clone();
                pressable(SharedString::from(format!("empty-{project:?}")), "Começar uma conversa")
                    .h(px(FOLDER))
                    .w_full()
                    .px_4()
                    .flex()
                    .items_center()
                    .text_sm()
                    .text_color(cx.ink().faint)
                    .hover(|s| s.text_color(cx.ink().ink))
                    .child("Nenhuma conversa. Começar uma")
                    .on_click(move |_, _, cx| {
                        nav::go(Route::Chat { chat: None, project: project.clone() }, cx)
                    })
                    .into_any_element()
            }
        }
    }

    /// O cabeçalho de um projeto: recolhe, começa uma conversa nele e recebe as arrastadas.
    fn folder(
        &self,
        project: Option<String>,
        name: &str,
        chats: usize,
        open: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let ink = cx.ink();
        let id = project.clone().unwrap_or_default();
        let (here, fresh, target) = (project.clone(), project.clone(), project.clone());
        let toggle = pressable(SharedString::from(format!("folder-{id}")), name.to_owned())
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap_2()
            .child(icon(if open { IconName::ChevronDown } else { IconName::ChevronRight }))
            .child(icon(if project.is_some() { IconName::Folder } else { IconName::House }))
            .child(div().truncate().font_weight(FontWeight::BOLD).child(name.to_owned()))
            .child(hud(chats.to_string()).text_color(ink.faint))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.project = here.clone();
                folders::toggle(here.as_deref(), cx);
            }));
        div()
            .h(px(FOLDER))
            .w_full()
            .pl_3()
            .pr_1()
            .flex()
            .items_center()
            .border_t_1()
            .border_color(ink.border)
            .text_color(if project == self.project { ink.ink } else { ink.muted })
            .drag_over::<Dragged>(move |s, _, _, _| s.bg(ink.ink).text_color(ink.paper))
            .on_drop(move |dragged: &Dragged, _, cx| {
                tell(MoveChat { chat: dragged.chat.clone(), project: target.clone() }, cx)
            })
            .child(toggle)
            .child(
                icon_button(
                    SharedString::from(format!("new-in-{id}")),
                    IconName::Plus,
                    "Nova conversa aqui",
                    cx,
                )
                .on_click(move |_, _, cx| nav::go(Route::Chat { chat: None, project: fresh.clone() }, cx)),
            )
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
        // A conversa aberta aparece invertida, como o resto do que está escolhido.
        let (quiet, mark, on_mark) = match active {
            true => (ink.paper.opacity(0.75), ink.paper, ink.ink),
            false => (ink.faint, ink.ink, ink.paper),
        };
        let open = chat.id.clone();
        let dragged = Dragged { chat: chat.id.clone(), title: chat.title.clone().into() };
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
            .map(|d| if active { d.bg(ink.ink) } else { d.hover(|s| s.bg(ink.hover)) })
            .child(
                div()
                    .truncate()
                    .text_color(if active { ink.paper } else { ink.text })
                    .font_weight(if active { FontWeight::BOLD } else { FontWeight::MEDIUM })
                    .child(chat.title.clone()),
            )
            .child(div().flex().justify_between().text_color(quiet).child(hud(chat.provider.name())).child(
                if running {
                    hud("rodando").px_1().bg(mark).text_color(on_mark)
                } else {
                    hud(when(chat.updated_at))
                },
            ))
            .on_click(move |_, _, cx| nav::go(Route::Chat { chat: Some(open.clone()), project: None }, cx))
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .context_menu(move |menu, _, _| chat_menu::menu(menu, &head, &projects, &drawer))
            .into_any_element()
    }
}

impl Render for Drawer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let rows = folders::rows(&self.chats, &self.projects, &folders::collapsed(cx), self.found.as_ref());
        let count =
            rows.iter().filter_map(|r| if let Row::Folder { chats, .. } = r { Some(chats) } else { None });
        let count: usize = count.sum();
        let title = if self.found.is_some() { "// Resultados" } else { "// Conversas" };
        let (fold, fold_label) = match folders::all_collapsed(&self.projects, cx) {
            true => (IconName::ChevronsUpDown, "Expandir tudo"),
            false => (IconName::ChevronsDownUp, "Recolher tudo"),
        };
        let project = self.project.clone();
        let height = |row: &Row| if matches!(row, Row::Chat(_)) { ROW } else { FOLDER };
        let sizes = Rc::new(rows.iter().map(|row| size(px(0.), px(height(row)))).collect::<Vec<_>>());
        let scroll = cx.default_global::<Folders>().scroll.clone();
        let draw = move |this: &mut Self, range: Range<usize>, _: &mut Window, cx: &mut Context<Self>| {
            // Entre o cálculo e o desenho, uma conversa pode ter saído.
            let there = |row: &&Row| !matches!(row, Row::Chat(i) if *i >= this.chats.len());
            rows[range].iter().filter(there).map(|row| this.draw(row, cx)).collect::<Vec<_>>()
        };
        let list = v_virtual_list(cx.entity(), "chats", sizes, draw).track_scroll(&scroll);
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
                            .items_center()
                            .gap_2()
                            .text_color(ink.muted)
                            .child(hud(title).flex_1().font_weight(FontWeight::BOLD))
                            .child(hud(format!("{count:02}")))
                            .child(icon_button("fold-all", fold, fold_label, cx).on_click(
                                cx.listener(|this, _, _, cx| folders::toggle_all(&this.projects, cx)),
                            )),
                    )
                    .child(button("new-chat", "Novo chat", true, cx).on_click(move |_, _, cx| {
                        nav::go(Route::Chat { chat: None, project: project.clone() }, cx)
                    }))
                    .child(Input::new(&self.search).id("search-chats").prefix(icon(IconName::Search))),
            )
            .child(div().relative().flex_1().min_h_0().child(list.size_full()).vertical_scrollbar(&scroll))
    }
}
