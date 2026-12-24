//! A aba de conversa: um botão por membro, o envio e o que mudou no chat dele. A primeira aba
//! junta tudo o que os agents esperam da pessoa.

use std::sync::Arc;

use gpui_kit::{
    component::input::{InputEvent, TextareaState},
    *,
};
use vesta_contract::{
    Event,
    chat::{Message, Messages},
    teams::*,
};

use super::asks;
use crate::{
    bridge::{ask, listen, notify},
    kit::{button, empty},
    live,
};

/// Quantas mensagens do chat do membro aparecem aqui; o resto se lê no próprio chat.
const RECENT: usize = 20;

pub struct Talk {
    pub(super) team: Team,
    /// [`HUMAN`] é a aba do que espera a pessoa.
    who: String,
    /// O chat lido e as mensagens dele.
    chat: Option<String>,
    pub(super) messages: Vec<Arc<Message>>,
    pub(super) input: Entity<TextareaState>,
    asks: asks::Boxes,
    pub(super) scroll: ScrollHandle,
    _watch: Subscription,
}

impl Talk {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        listen(cx, Self::on_event);
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .submit_on_enter(true)
                .placeholder("Sua mensagem (Enter envia, Shift+Enter quebra a linha)")
        });
        let watch = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
                this.send(window, cx);
            }
        });
        Self {
            team: Team::default(),
            who: String::new(),
            chat: None,
            messages: Vec::new(),
            input,
            asks: Default::default(),
            scroll: ScrollHandle::new(),
            _watch: watch,
        }
    }

    pub fn set_team(&mut self, team: Team, cx: &mut Context<Self>) {
        self.team = team;
        if self.who != HUMAN && self.team.member(&self.who).is_none() {
            self.who = self.team.lead().map(|m| m.id.clone()).unwrap_or_default();
            self.scroll.scroll_to_bottom();
        }
        self.follow(cx);
        cx.notify();
    }

    /// A conversa abre no fim.
    pub fn reveal(&self) {
        self.scroll.scroll_to_bottom();
    }

    pub fn show(&mut self, who: String, cx: &mut Context<Self>) {
        self.who = who;
        self.follow(cx);
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    /// Lê o chat do membro aberto quando ele muda (ou nasce no primeiro turno).
    fn follow(&mut self, cx: &mut Context<Self>) {
        let chat = self.team.member(&self.who).and_then(|m| m.chat_id.clone());
        if chat != self.chat {
            self.chat = chat;
            self.messages.clear();
            self.load(cx);
        }
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.clone() else { return };
        ask(Messages { chat: chat.clone(), before: None, limit: RECENT }, cx, move |this, page, cx| {
            if this.chat.as_ref() == Some(&chat) {
                this.messages = page.messages;
                this.scroll.scroll_to_bottom();
                cx.notify();
            }
        });
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        let mine = |chat: &String| Some(chat) == self.chat.as_ref();
        if let Some((chat, id)) = live::target(&event) {
            if Some(chat) == self.chat.as_deref()
                && let Some(at) = self.messages.iter().rposition(|m| m.id == id)
            {
                live::apply(Arc::make_mut(&mut self.messages[at]), event);
                cx.notify();
            }
            return;
        }
        match event {
            Event::Message { chat, message } if mine(&chat) => {
                match self.messages.iter().position(|m| m.id == message.id) {
                    Some(at) => self.messages[at] = message,
                    None => {
                        self.messages.push(message);
                        self.scroll.scroll_to_bottom();
                    }
                }
                cx.notify();
            }
            _ => {}
        }
    }

    pub(super) fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return notify("Escreva a mensagem.", cx);
        }
        let say = SayToMember { team: self.team.id.clone(), member: self.who.clone(), text };
        self.input.update(cx, |input, cx| input.set_value("", window, cx));
        self.scroll.scroll_to_bottom();
        ask(say, cx, |_, _, _| ());
    }

    fn tabs(&self, cx: &Context<Self>) -> Div {
        let waiting = self.team.open_asks().count();
        let this = cx.entity();
        let tab = |id: String, label: String, solid: bool| {
            let this = this.clone();
            button(SharedString::from(format!("talk-tab-{id}")), label, solid, cx)
                .on_click(move |_, _, cx| this.update(cx, |this, cx| this.show(id.clone(), cx)))
        };
        let mine = tab(HUMAN.into(), format!("Esperando você ({waiting})"), self.who == HUMAN);
        let members = self.team.members.iter().map(|m| {
            let label = if m.busy { format!("{} ···", m.name) } else { m.name.clone() };
            tab(m.id.clone(), label, self.who == m.id)
        });
        div().flex().flex_wrap().gap_2().child(mine).children(members)
    }

    fn waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        asks::sync(&mut self.asks, &[&self.team], false, window, cx);
        let boxes = asks::ordered(&self.asks, cx);
        if boxes.is_empty() {
            let text = "Quando um agent pedir o seu sim ou perguntar algo, aparece aqui.";
            return empty("Nada esperando você.", text, cx).into_any_element();
        }
        div()
            .id("talk-asks")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(div().flex().flex_col().gap_3().children(boxes))
            .into_any_element()
    }
}

impl Render for Talk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = self.tabs(cx);
        let body = match self.team.member(&self.who) {
            Some(member) => self.thread(member, cx).into_any_element(),
            None => self.waiting(window, cx),
        };
        div().size_full().flex().flex_col().gap_3().child(tabs).child(body)
    }
}
