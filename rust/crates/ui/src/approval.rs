//! O que um celular pediu e só acontece com um "sim" neste computador. Aparece sobre qualquer tela.

use gpui_kit::*;
use vesta_contract::{
    Event,
    event::Domain,
    remote::{AnswerApproval, RemoteApproval, RemoteApprovals},
};

use crate::{
    bridge::{ask, listen, tell},
    kit::{button, hard_shadow, section},
    theme::ActiveInk,
};

/// A fila de pedidos; o mais antigo aparece primeiro.
pub struct Approvals {
    waiting: Vec<RemoteApproval>,
}

impl Approvals {
    pub fn new(cx: &mut Context<Self>) -> Self {
        listen(cx, |this: &mut Self, event, cx| {
            if matches!(event, Event::Changed(Domain::Remote)) {
                this.load(cx);
            }
        });
        let mut this = Self { waiting: Vec::new() };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        ask(RemoteApprovals, cx, |this, waiting, cx| {
            if this.waiting != waiting {
                // Um pedido que chega com o app atrás de outras janelas não pode expirar sem ninguém ver.
                if waiting.len() > this.waiting.len() {
                    cx.activate(false);
                }
                this.waiting = waiting;
                cx.notify();
            }
        });
    }
}

impl Render for Approvals {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(asked) = self.waiting.first() else { return div() };
        let ink = cx.ink();
        let answer = |id: &'static str, label: SharedString, allow: bool| {
            let approval = asked.id.clone();
            // Recusar é a ação em destaque: o "sim" tem que ser de propósito.
            button(id, label, !allow, cx)
                .on_click(move |_, _, cx| tell(AnswerApproval { id: approval.clone(), allow }, cx))
        };
        let card = div()
            .w(px(480.))
            .p_6()
            .flex()
            .flex_col()
            .gap_4()
            .bg(ink.bg)
            .border_1()
            .border_color(ink.ink)
            .shadow(hard_shadow(ink.line, 6.))
            .child(section("Pedido do celular", cx))
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink.ink)
                    .child(asked.message.clone()),
            )
            .child(div().text_color(ink.muted).child(asked.detail.clone()))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(answer("approval-allow", asked.ok_label.clone().into(), true))
                    .child(answer("approval-deny", "Recusar".into(), false)),
            );
        // Enquanto há um pedido, nada atrás dele recebe cliques.
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(ink.bg.opacity(0.7))
            .child(card)
    }
}
