//! O que um agent espera da pessoa: um sim ou não, ou uma resposta escrita.

use std::collections::HashMap;

use gpui_kit::{
    component::input::{Input, InputEvent, InputState},
    *,
};
use vesta_contract::teams::*;

use crate::{
    bridge::{notify, request},
    format::when,
    kit::{button, hud, panel, tag},
    paint,
    theme::ActiveInk,
};

pub struct AskBox {
    team: String,
    ask: Ask,
    /// Quem perguntou e, na lista, de qual equipe.
    who: String,
    input: Entity<InputState>,
    sending: bool,
    _watch: Subscription,
}

pub type Boxes = HashMap<String, Entity<AskBox>>;

/// Mantém uma caixa por pergunta aberta, sem perder o que já foi digitado nela.
pub fn sync(boxes: &mut Boxes, teams: &[&Team], named: bool, window: &mut Window, cx: &mut App) {
    let key = |team: &Team, ask: &Ask| format!("{}-{}", team.id, ask.id);
    boxes.retain(|k, _| teams.iter().any(|t| t.open_asks().any(|a| key(t, a) == *k)));
    for team in teams {
        for open in team.open_asks() {
            boxes.entry(key(team, open)).or_insert_with(|| {
                let mut who = team.name_of(&open.from).to_owned();
                if named {
                    who = format!("{who} · {}", team.name);
                }
                let (team, open) = (team.id.clone(), open.clone());
                cx.new(|cx| AskBox::new(team, open, who, window, cx))
            });
        }
    }
}

/// As caixas na ordem em que as perguntas chegaram.
pub fn ordered(boxes: &Boxes, cx: &App) -> Vec<Entity<AskBox>> {
    let mut list: Vec<_> = boxes.values().cloned().collect();
    list.sort_by_key(|b| b.read(cx).ask.at);
    list
}

impl AskBox {
    fn new(team: String, open: Ask, who: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = match open.kind {
            AskKind::Human => "Um motivo ou um ajuste (opcional)",
            AskKind::Ask => "Sua resposta",
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let watch = cx.subscribe(&input, |this: &mut Self, _, event: &InputEvent, cx| {
            // Num pedido de sim, o Enter não escolhe por ninguém.
            if matches!(event, InputEvent::PressEnter { .. }) && this.ask.kind == AskKind::Ask {
                this.answer(None, cx);
            }
        });
        Self { team, ask: open, who, input, sending: false, _watch: watch }
    }

    fn answer(&mut self, decision: Option<AskDecision>, cx: &mut Context<Self>) {
        let written = self.input.read(cx).value().trim().to_owned();
        let text = match decision {
            Some(AskDecision::Yes) => format!("Sim, pode. {written}"),
            Some(AskDecision::No) => format!("Não. {written}"),
            None => written,
        };
        if text.is_empty() {
            return notify("Escreva a resposta.", cx);
        }
        if std::mem::replace(&mut self.sending, true) {
            return;
        }
        let answer = AnswerAsk { team: self.team.clone(), ask: self.ask.id.clone(), text, decision };
        let reply = request(answer, cx);
        cx.spawn(async move |this, cx| {
            let reply = reply.await;
            let _ = this.update(cx, |this, cx| match reply {
                Ok(_) => notify("Resposta enviada", cx),
                // Falhou: os botões voltam a valer.
                Err(error) => {
                    this.sending = false;
                    notify(error.to_string(), cx);
                }
            });
        })
        .detach();
    }
}

impl Render for AskBox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let yes_no = self.ask.kind == AskKind::Human;
        let id = |what: &str| SharedString::from(format!("{what}-{}-{}", self.team, self.ask.id));
        let choice = |what: &str, label: &'static str, solid, decision, cx: &Context<Self>| {
            button(id(what), label, solid, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.answer(decision, cx)))
        };
        let actions = if yes_no {
            div()
                .flex()
                .gap_2()
                .child(choice("accept", "Aceitar", true, Some(AskDecision::Yes), cx))
                .child(choice("refuse", "Recusar", false, Some(AskDecision::No), cx))
        } else {
            div().flex().child(choice("reply", "Responder", true, None, cx))
        };
        panel(cx).flex().child(paint::hatch(ink.ink).w(px(6.)).flex_none()).child(
            div()
                .flex_1()
                .min_w_0()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(hud(&self.who).font_weight(FontWeight::BOLD).text_color(ink.ink))
                        .child(tag(if yes_no { "pede o seu sim" } else { "pergunta" }, true, cx))
                        .child(div().flex_1())
                        .child(hud(when(self.ask.at)).text_color(ink.faint)),
                )
                .child(div().w_full().child(self.ask.text.clone()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().min_w_0().child(Input::new(&self.input).id(id("answer"))))
                        .child(actions),
                ),
        )
    }
}
