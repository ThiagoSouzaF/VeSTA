//! O que as IAs estão fazendo agora, em todas as conversas.

mod group;

use std::{collections::HashSet, time::Duration};

use gpui_kit::*;
use vesta_contract::{
    Event,
    chat::{ChatHead, Chats, FollowingChats, Messages, Running},
    event::Domain,
    now,
    project::{Project, Projects},
};

use crate::{
    bridge::{ask, listen},
    kit::{heading, hud, page, panel, segmented},
    live,
    theme::ActiveInk,
};
use group::Group;

/// O que terminou há menos que isso ainda aparece em "Tudo".
const RECENT_MS: i64 = 30 * 60 * 1000;
/// Mensagens lidas de cada conversa.
const PAGE: usize = 12;
const TICK: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq)]
enum Scope {
    Running,
    All,
}

pub struct ActivityScreen {
    groups: Vec<Group>,
    projects: Vec<Project>,
    scope: Scope,
    /// As respostas com a lista aberta.
    open: HashSet<String>,
    _tick: Task<()>,
}

impl ActivityScreen {
    pub fn new(cx: &mut Context<Self>) -> Self {
        listen(cx, Self::on_event);
        ask(Projects, cx, |this: &mut Self, projects, cx| (this.projects = projects, cx.notify()).1);
        ask(Chats, cx, |_, chats, cx| {
            ask(Running, cx, move |this, running, cx| {
                for chat in chats {
                    let running = running.contains(&chat.id);
                    if running || chat.updated_at >= now() - RECENT_MS {
                        this.follow(chat, running, cx);
                    }
                }
                this.load_following(cx);
            });
        });
        // Os prazos e o que é recente mudam com o relógio.
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        Self {
            groups: Vec::new(),
            projects: Vec::new(),
            scope: Scope::Running,
            open: HashSet::new(),
            _tick: tick,
        }
    }

    fn group(&mut self, chat: &str) -> Option<&mut Group> {
        self.groups.iter_mut().find(|g| g.head.id == chat)
    }

    /// Passa a mostrar uma conversa.
    fn follow(&mut self, head: ChatHead, running: bool, cx: &mut Context<Self>) {
        let chat = head.id.clone();
        self.groups.push(Group::new(head, running));
        ask(Messages { chat: chat.clone(), before: None, limit: PAGE }, cx, move |this, page, cx| {
            if let Some(group) = this.group(&chat) {
                page.messages.into_iter().for_each(|m| group.put_older(m));
                cx.notify();
            }
        });
    }

    fn load_following(&mut self, cx: &mut Context<Self>) {
        ask(FollowingChats, cx, |this, mut following, cx| {
            for group in &mut this.groups {
                let at = following.iter().position(|f| f.chat == group.head.id);
                group.following = at.map(|at| following.swap_remove(at));
            }
            cx.notify();
        });
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        if let Some((chat, message)) = live::target(&event) {
            let (chat, message) = (chat.to_owned(), message.to_owned());
            // O texto da resposta não aparece aqui: nada a redesenhar.
            if matches!(event, Event::Text { .. }) {
                return;
            }
            if let Some(group) = self.group(&chat) {
                group.change(&message, event);
                cx.notify();
            }
            return;
        }
        match event {
            Event::ChatChanged(head) => match self.group(&head.id) {
                Some(group) => group.head = head,
                None if head.updated_at >= now() - RECENT_MS => self.follow(head, false, cx),
                None => return,
            },
            Event::ChatRemoved { chat } => self.groups.retain(|g| g.head.id != chat),
            Event::Message { chat, message } => {
                let Some(group) = self.group(&chat) else { return };
                group.put(message);
            }
            Event::TurnStarted { chat } => self.set_running(&chat, true),
            Event::TurnEnded { chat, .. } => self.set_running(&chat, false),
            Event::Changed(Domain::Following) => return self.load_following(cx),
            _ => return,
        }
        cx.notify();
    }

    fn set_running(&mut self, chat: &str, running: bool) {
        if let Some(group) = self.group(chat) {
            group.running = running;
        }
    }

    fn toggle(&mut self, message: &str, cx: &mut Context<Self>) {
        if !self.open.remove(message) {
            self.open.insert(message.to_owned());
        }
        cx.notify();
    }

    /// As que trabalham agora em cima, depois as mais recentes.
    fn visible(&self) -> Vec<&Group> {
        let since = now() - RECENT_MS;
        let show =
            |g: &&Group| g.busy() || (self.scope == Scope::All && g.last_at() >= since && g.has_work());
        let mut groups: Vec<_> = self.groups.iter().filter(show).collect();
        groups.sort_by_key(|g| std::cmp::Reverse((g.busy(), g.last_at())));
        groups
    }

    fn numbers(&self, cx: &App) -> impl IntoElement {
        let ink = cx.ink();
        let working = self.groups.iter().filter(|g| g.running).count();
        let sum = |count: fn(&Group) -> usize| self.groups.iter().map(count).sum::<usize>();
        let chips = [
            (working, "IA trabalhando", "IAs trabalhando"),
            (sum(Group::running_subagents), "subagente", "subagentes"),
            (sum(Group::running_steps), "ação em andamento", "ações em andamento"),
            (sum(Group::waiting), "em segundo plano", "em segundo plano"),
        ];
        div().flex().gap_3().mb_5().children(chips.map(|(n, one, many)| {
            panel(cx)
                .flex_1()
                .p_4()
                .child(
                    div().text_2xl().font_weight(FontWeight::BOLD).text_color(ink.ink).child(n.to_string()),
                )
                .child(hud(if n == 1 { one } else { many }).text_color(ink.muted))
        }))
    }
}

impl Render for ActivityScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let this = cx.entity();
        let scopes = [(Scope::Running, "Rodando"), (Scope::All, "Últimos 30 minutos")];
        let scope = segmented("scope", &scopes, self.scope, cx, move |scope, _, cx| {
            this.update(cx, |this, cx| (this.scope = scope, cx.notify()).1)
        });
        let visible = self.visible();
        let empty = visible.is_empty().then(|| {
            let text = match self.scope {
                Scope::Running => "Nenhuma IA trabalhando agora.",
                Scope::All => "Nada nos últimos 30 minutos.",
            };
            panel(cx).p_6().text_color(ink.muted).child(text)
        });
        let project = |g: &Group| self.projects.iter().find(|p| Some(&p.id) == g.head.project_id.as_ref());
        let groups: Vec<_> = visible
            .into_iter()
            .map(|g| g.render(project(g).map(|p| p.name.as_str()), &self.open, &cx.entity(), cx))
            .collect();
        page(
            "activity",
            div()
                .flex()
                .flex_col()
                .child(heading(
                    2,
                    "Atividade",
                    "O que está acontecendo.",
                    "O trabalho das suas IAs, ao vivo.",
                    cx,
                ))
                .child(self.numbers(cx))
                .child(div().flex().mb_4().child(scope))
                .child(div().flex().flex_col().gap_4().children(groups).children(empty)),
        )
    }
}
