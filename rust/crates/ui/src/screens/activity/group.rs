//! Uma conversa na tela Atividade: as respostas recentes e o que cada uma está fazendo.

use std::{collections::HashSet, sync::Arc};

use gpui_kit::{prelude::FluentBuilder, *};
use vesta_contract::{
    Event,
    chat::{ChatHead, Following, Message, Role as Author, StopChat, TaskStatus},
};

use super::ActivityScreen;
use crate::{
    activity,
    bridge::tell,
    following,
    format::when,
    kit::{button, hud, panel, pressable},
    live,
    nav::{self, Route},
    theme::ActiveInk,
};

const TURNS: usize = 4;

pub struct Group {
    pub head: ChatHead,
    pub running: bool,
    pub following: Option<Following>,
    /// As respostas, da mais antiga para a mais nova.
    answers: Vec<Arc<Message>>,
}

impl Group {
    pub fn new(head: ChatHead, running: bool) -> Self {
        Self { head, running, following: None, answers: Vec::new() }
    }

    pub fn put(&mut self, message: Arc<Message>) {
        if message.role == Author::User {
            return;
        }
        match self.answers.iter_mut().find(|m| m.id == message.id) {
            Some(old) => *old = message,
            None => {
                self.answers.push(message);
                let extra = self.answers.len().saturating_sub(TURNS);
                self.answers.drain(..extra);
            }
        }
    }

    /// Uma resposta lida do histórico: a que já chegou por evento é mais nova que ela.
    pub fn put_older(&mut self, message: Arc<Message>) {
        if self.answers.iter().all(|m| m.id != message.id) {
            self.put(message);
            self.answers.sort_by_key(|m| m.created_at);
        }
    }

    pub fn change(&mut self, message: &str, event: Event) {
        if let Some(old) = self.answers.iter_mut().find(|m| m.id == message) {
            live::apply(Arc::make_mut(old), event);
        }
    }

    pub fn busy(&self) -> bool {
        self.running || self.following.is_some()
    }

    pub fn last_at(&self) -> i64 {
        self.answers.last().map_or(self.head.updated_at, |m| m.ended_at.unwrap_or(m.created_at))
    }

    pub fn has_work(&self) -> bool {
        self.answers.iter().any(|m| works(m))
    }

    pub fn running_subagents(&self) -> usize {
        let subagents = self.answers.iter().flat_map(|m| &m.subagents);
        subagents.filter(|s| s.status == TaskStatus::Running).count()
    }

    pub fn running_steps(&self) -> usize {
        let steps = self.answers.iter().flat_map(|m| &m.activities);
        steps.filter(|a| a.status == TaskStatus::Running && !a.background && !a.detached).count()
    }

    pub fn waiting(&self) -> usize {
        self.following.as_ref().map_or(0, |f| f.tasks.len())
    }

    pub fn render(
        &self,
        project: Option<&str>,
        open: &HashSet<String>,
        screen: &Entity<ActivityScreen>,
        cx: &App,
    ) -> AnyElement {
        let ink = cx.ink();
        let (chat, stop) = (self.head.id.clone(), self.head.id.clone());
        let place = [self.head.provider.name(), project.unwrap_or("Espaço pessoal")].join(" · ");
        let title = pressable(SharedString::from(format!("open-{chat}")), self.head.title.clone())
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .truncate()
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink.ink)
                    .child(self.head.title.clone()),
            )
            .child(hud(place).truncate().text_color(ink.faint))
            .on_click(move |_, _, cx| nav::go(Route::Chat { chat: Some(chat.clone()), project: None }, cx));
        let state = match self.running {
            true => hud("trabalhando").px_1().bg(ink.ink).text_color(ink.paper),
            false => hud(when(self.last_at())).text_color(ink.faint),
        };
        let header = div().flex().items_center().gap_3().child(title).child(state).when(self.running, |d| {
            let id = SharedString::from(format!("stop-{stop}"));
            d.child(button(id, "Parar", false, cx).on_click(move |_, _, cx| tell(StopChat(stop.clone()), cx)))
        });
        let turns = self.answers.iter().rev().filter(|m| works(m)).filter_map(|m| {
            let (screen, id) = (screen.clone(), m.id.clone());
            // A resposta em andamento já aparece aberta; tocar nela inverte.
            let live = self.running && self.answers.last().is_some_and(|last| last.id == m.id);
            let toggle = move |cx: &mut App| screen.update(cx, |s, cx| s.toggle(&id, cx));
            activity::list(m, live != open.contains(&m.id), toggle, cx)
        });
        panel(cx)
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .child(header)
            .children(self.following.as_ref().map(|f| following::bar(f, cx)))
            .children(turns)
            .into_any_element()
    }
}

fn works(message: &Message) -> bool {
    !message.activities.is_empty() || !message.subagents.is_empty()
}
