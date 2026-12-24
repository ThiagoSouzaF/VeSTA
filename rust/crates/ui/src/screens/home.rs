use std::collections::{HashMap, HashSet};

use gpui_kit::{
    TestSupportExt,
    assets::IconName,
    component::input::{Input, InputEvent, InputState},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    Event,
    chat::{ChatHead, Chats, CreateChat, Running, SendMessage},
    event::Domain,
    project::{AddProject, Project, Projects},
};

use crate::{
    bridge::{ask, listen, notify, tell},
    format::{plural, when},
    kit::{Pressable, hard_shadow, heading, hud, icon, page, segmented},
    nav::{self, Route},
    theme::{ActiveInk, MONO},
};

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Recent,
    Name,
}

/// O que a lista precisa saber das conversas de um projeto.
#[derive(Clone, Copy, Default)]
struct Activity {
    chats: usize,
    last: i64,
    running: usize,
}

pub struct Home {
    projects: Vec<Project>,
    chats: Vec<ChatHead>,
    running: HashSet<String>,
    sort: Sort,
    search: Entity<InputState>,
    quick: Entity<InputState>,
    _watch: [Subscription; 2],
}

impl Home {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Buscar projeto"));
        let quick =
            cx.new(|cx| InputState::new(window, cx).placeholder("Ou pergunte algo rápido, sem projeto…"));
        let watch = [
            cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&quick, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.ask_quick(cx);
                }
            }),
        ];
        listen(cx, Self::on_event);
        let mut this = Self {
            projects: Vec::new(),
            chats: Vec::new(),
            running: HashSet::new(),
            sort: Sort::Recent,
            search,
            quick,
            _watch: watch,
        };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        ask(Projects, cx, |this, projects, cx| (this.projects = projects, cx.notify()).1);
        ask(Chats, cx, |this, chats, cx| (this.chats = chats, cx.notify()).1);
        ask(Running, cx, |this, running, cx| {
            this.running = running.into_iter().collect();
            cx.notify();
        });
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Changed(Domain::Projects) => self.load(cx),
            Event::ChatChanged(chat) => {
                self.chats.retain(|c| c.id != chat.id);
                self.chats.insert(0, chat);
            }
            Event::ChatRemoved { chat } => self.chats.retain(|c| c.id != chat),
            Event::TurnStarted { chat } => drop(self.running.insert(chat)),
            Event::TurnEnded { chat, .. } => drop(self.running.remove(&chat)),
            _ => return,
        }
        cx.notify();
    }

    fn ask_quick(&mut self, cx: &mut Context<Self>) {
        let text = self.quick.read(cx).value().to_string();
        if text.trim().is_empty() {
            return;
        }
        ask(CreateChat::default(), cx, |_, chat, cx| {
            tell(SendMessage { chat: chat.id.clone(), text, ..Default::default() }, cx);
            nav::go(Route::Chat { chat: Some(chat.id), project: None }, cx);
        });
    }

    fn connect_folder(&mut self, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: false, directories: true, multiple: false, prompt: None };
        let paths = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let _ = this.update(cx, |_, cx| {
                for path in paths {
                    ask(AddProject { path: path.to_string_lossy().into_owned() }, cx, |_, project, cx| {
                        notify(format!("{} conectado.", project.name), cx);
                    });
                }
            });
        })
        .detach();
    }

    fn activity(&self) -> HashMap<Option<&str>, Activity> {
        let mut by_project: HashMap<_, Activity> = HashMap::new();
        for chat in self.chats.iter().filter(|c| c.is_listed()) {
            let activity = by_project.entry(chat.project_id.as_deref()).or_default();
            activity.chats += 1;
            activity.last = activity.last.max(chat.updated_at);
            activity.running += usize::from(self.running.contains(&chat.id));
        }
        by_project
    }

    fn tiles(&self, cx: &App) -> Vec<AnyElement> {
        let activity = self.activity();
        let needle = self.search.read(cx).value().trim().to_lowercase();
        let of = |id: Option<&str>| activity.get(&id).copied().unwrap_or_default();
        let mut list: Vec<_> = self
            .projects
            .iter()
            .map(|p| (Some(p.id.clone()), p.name.clone(), p.path.clone(), of(Some(&p.id))))
            .chain([(None, "Espaço pessoal".into(), "Conversas sem pasta".into(), of(None))])
            .filter(|(_, name, path, _)| {
                name.to_lowercase().contains(&needle) || path.to_lowercase().contains(&needle)
            })
            .collect();
        match self.sort {
            Sort::Recent => list.sort_by_key(|(.., activity)| std::cmp::Reverse(activity.last)),
            Sort::Name => list.sort_by_key(|(_, name, ..)| name.to_lowercase()),
        }
        list.into_iter().map(|(id, name, path, a)| tile(id, name, path, a, cx).into_any_element()).collect()
    }
}

fn tile(
    project: Option<String>,
    name: String,
    path: String,
    activity: Activity,
    cx: &App,
) -> impl IntoElement {
    let ink = cx.ink();
    let letter = if project.is_some() { name.chars().next().unwrap_or('?') } else { '~' };
    let id = SharedString::from(format!("project-{}", project.as_deref().unwrap_or("personal")));
    let last = if activity.last > 0 { when(activity.last) } else { "nova".into() };
    frame(id, name.clone(), cx)
        .child(
            div()
                .flex()
                .justify_between()
                .child(
                    div()
                        .text_size(rems(2.))
                        .line_height(relative(1.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink.ink)
                        .child(letter.to_uppercase().to_string()),
                )
                .when(activity.running > 0, |d| {
                    d.child(
                        hud(format!("{} rodando", activity.running))
                            .px_2()
                            .bg(ink.ink)
                            .text_color(ink.paper)
                            .h(px(20.)),
                    )
                }),
        )
        .child(div().mt_auto().truncate().font_weight(FontWeight::BOLD).text_color(ink.ink).child(name))
        .child(div().truncate().text_xs().font_family(MONO).text_color(ink.faint).child(path))
        .child(
            div()
                .flex()
                .justify_between()
                .text_xs()
                .text_color(ink.muted)
                .child(plural(activity.chats, "conversa", "conversas"))
                .child(last),
        )
        .on_click(move |_, _, cx| nav::go(Route::Chat { chat: None, project: project.clone() }, cx))
}

fn frame(id: SharedString, label: String, cx: &App) -> Pressable {
    let ink = cx.ink();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .test_support()
        .flex()
        .flex_col()
        .gap_1()
        .w(px(238.))
        .h(px(150.))
        .p_4()
        .bg(ink.panel)
        .border_1()
        .border_color(ink.border)
        .cursor_pointer()
        .hover(|s| s.border_color(ink.ink).shadow(hard_shadow(ink.ink, 4.)))
}

impl Render for Home {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let this = cx.entity();
        let sorts = [(Sort::Recent, "Recentes"), (Sort::Name, "A–Z")];
        let sort = segmented("sort", &sorts, self.sort, cx, move |sort, _, cx| {
            this.update(cx, |this, cx| (this.sort = sort, cx.notify()).1);
        });
        let connect = frame("connect".into(), "Conectar uma pasta".into(), cx)
            .items_center()
            .justify_center()
            .gap_3()
            .border_dashed()
            .text_color(ink.muted)
            .child(icon(IconName::FolderPlus).size(px(26.)))
            .child("Conectar uma pasta")
            .on_click(cx.listener(|this, _, _, cx| this.connect_folder(cx)));
        page(
            "home",
            div()
                .child(heading(
                    0,
                    "Início",
                    "Em que vamos trabalhar hoje?",
                    "Escolha um projeto para abrir as conversas dele.",
                    cx,
                ))
                .child(
                    div().flex().justify_between().mb_5().child(sort).child(
                        div().w(px(240.)).child(Input::new(&self.search).prefix(icon(IconName::Search))),
                    ),
                )
                .child(div().flex().flex_wrap().gap_4().children(self.tiles(cx)).child(connect))
                .child(
                    div()
                        .mt_8()
                        .child(Input::new(&self.quick).id("quick").h(px(46.)).prefix(icon(IconName::Zap)))
                        .child(hud("Vai para o Espaço pessoal").mt_2().text_color(ink.faint)),
                ),
        )
    }
}
