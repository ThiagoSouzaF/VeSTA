//! Pedir o refino: a IA, o modelo e o objetivo; depois, o caminho para a conversa.

use gpui_kit::{component::input::Input, prelude::FluentBuilder, *};
use vesta_contract::{ai::Provider, refine::*};

use super::{RefineScreen, Subject};
use crate::{
    kit::{button, button_off, field, installed_ais, models_of, panel, picker, section, warning},
    nav::{self, Route},
    theme::ActiveInk,
};

fn open_chat(chat: String, cx: &mut App) {
    nav::go(Route::Chat { chat: Some(chat), project: None }, cx);
}

impl RefineScreen {
    /// A escolha da pessoa; sem ela, a IA do agent (ou a primeira instalada).
    fn who(&self) -> Option<(Provider, String)> {
        let ais = installed_ais(&self.connections);
        let subject = self.subject.as_ref()?;
        let own = subject.provider.filter(|p| ais.iter().any(|a| a.0 == *p));
        self.chosen
            .clone()
            .or_else(|| own.map(|p| (p, subject.model.clone())))
            .or_else(|| ais.first().map(|a| (a.0, String::new())))
    }

    pub(super) fn start(&mut self, cx: &mut Context<Self>) {
        let goal = self.goal.read(cx).value().trim().to_owned();
        // Com a conversa aberta, sem nada a dizer é só ir até ela.
        if let Some(chat) = self.chat.clone().filter(|_| goal.is_empty()) {
            return open_chat(chat, cx);
        }
        let (provider, model) = match self.who() {
            Some((provider, model)) => (Some(provider), model),
            None => (None, String::new()),
        };
        let start = StartRefine { target: self.target.clone(), provider, model, goal };
        self.change(start, cx, |_, chat, cx| open_chat(chat, cx));
    }

    fn pickers(&self, cx: &Context<Self>) -> Option<Div> {
        let (provider, model) = self.who()?;
        let this = cx.entity();
        let ais = installed_ais(&self.connections);
        let ai = picker("refine-ai", ais, &provider, cx, move |ai, _, cx| {
            this.update(cx, |this, cx| (this.chosen = Some((ai, String::new())), cx.notify()).1);
        });
        let this = cx.entity();
        let models = models_of(&self.connections, provider);
        let models = picker("refine-model", models, &model, cx, move |model, _, cx| {
            this.update(cx, |this, cx| (this.chosen = Some((provider, model)), cx.notify()).1);
        });
        Some(div().flex().flex_wrap().gap_4().child(field("IA", ai, cx)).child(field("Modelo", models, cx)))
    }

    pub(super) fn start_panel(&self, subject: &Subject, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let open = self.chat.clone();
        let no_ai = open.is_none() && installed_ais(&self.connections).is_empty();
        let reads = match self.target {
            Target::Skill { .. } => "o texto, os usos recentes",
            Target::Agent { .. } => "a tarefa, as execuções, as lições",
        };
        let intro = match &open {
            Some(_) => format!("Já há uma conversa sobre o refino de {}.", subject.label),
            None => format!("A IA lê {reads} e a memória, conversa com você e propõe uma versão nova."),
        };
        let label = if open.is_some() { "Enviar o pedido" } else { "Refinar com IA" };
        let send = if self.busy || no_ai {
            button_off(label, cx).into_any_element()
        } else {
            button("start-refine", label, open.is_none(), cx)
                .on_click(cx.listener(|this, _, _, cx| this.start(cx)))
                .into_any_element()
        };
        panel(cx)
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .child(section("Conversar com uma IA", cx))
            .child(div().w_full().text_color(ink.muted).child(intro))
            .when(open.is_none(), |d| d.children(self.pickers(cx)))
            .when(no_ai, |d| d.child(warning("Nenhuma IA instalada. Confira as Conexões.", cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&self.goal).id("refine-goal")))
                    .child(send),
            )
            .children(open.map(|chat| {
                div().flex().child(
                    button("open-refine-chat", "Abrir a conversa do refino", true, cx)
                        .on_click(move |_, _, cx| open_chat(chat.clone(), cx)),
                )
            }))
    }
}
