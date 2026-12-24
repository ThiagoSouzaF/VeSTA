//! A linha do tempo das execuções, da mais nova para a mais antiga.

use gpui_kit::{prelude::FluentBuilder, *};
use vesta_contract::agents::{Run, RunStatus};

use super::{detail::AgentView, words};
use crate::{
    kit::{button, empty, hud, tag},
    nav::{self, Route},
    paint,
    theme::ActiveInk,
};

impl AgentView {
    pub(super) fn runs(&self, cx: &Context<Self>) -> Div {
        if self.agent.runs.is_empty() {
            return empty("Ainda não rodou", "Use \"Rodar agora\" para ver como fica.", cx);
        }
        let rows = self.agent.runs.iter().map(|run| self.run(run, cx));
        div().flex().flex_col().children(rows.collect::<Vec<_>>())
    }

    fn run(&self, run: &Run, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        // Cheio: deu certo; hachurado: falhou; vazado: em andamento.
        let mark = match run.status {
            RunStatus::Ok => div().bg(ink.ink),
            RunStatus::Error => paint::hatch(ink.ink).border_1().border_color(ink.ink),
            RunStatus::Running => div().border_2().border_color(ink.ink),
        };
        let open = |id: &'static str, label: &'static str, chat: &Option<String>| {
            let chat = chat.clone().filter(|c| self.around.chats.contains(c))?;
            let id = SharedString::from(format!("{id}-{}", run.id));
            Some(button(id, label, false, cx).on_click(move |_, _, cx| {
                nav::go(Route::Chat { chat: Some(chat.clone()), project: None }, cx)
            }))
        };
        let chat = open("run-chat", "Abrir conversa", &run.chat_id);
        let check = open("run-check", "Ver conferência", &run.check_chat_id);
        let links = chat.is_some() || check.is_some();
        div()
            .flex()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .flex_none()
                    .pt(px(3.))
                    .child(mark.size(px(11.)).flex_none())
                    .child(div().w(px(1.)).flex_1().bg(ink.line)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pb_4()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(tag(words::verdict(run), run.status != RunStatus::Ok, cx))
                            .child(
                                hud(words::run_facts(run, vesta_contract::now()))
                                    .min_w_0()
                                    .text_color(ink.muted),
                            ),
                    )
                    .child(div().child(words::outcome_text(run).to_owned()))
                    .when(links, |d| {
                        d.child(div().flex().flex_wrap().gap_2().children(chat).children(check))
                    }),
            )
    }
}
