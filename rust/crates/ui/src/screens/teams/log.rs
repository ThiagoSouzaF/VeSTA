//! As mensagens da equipe, a mais nova primeiro.

use gpui_kit::{prelude::FluentBuilder, *};
use vesta_contract::teams::*;

use super::words;
use crate::{
    format::when,
    kit::{empty, hud, tag},
    theme::ActiveInk,
};

pub fn view(team: &Team, cx: &App) -> impl IntoElement {
    let ink = cx.ink();
    let lines = team.messages.iter().rev().map(|m| {
        let note = m.kind == MessageKind::Note;
        let who = words::sender(team, m.from.as_deref());
        let route = match (&m.to, note) {
            (Some(to), false) => format!("{who} → {}", team.name_of(to)),
            _ => who.to_owned(),
        };
        div()
            .flex()
            .gap_3()
            .py_2()
            .border_b_1()
            .border_color(ink.border)
            .child(div().flex_none().w(px(76.)).child(hud(when(m.at)).text_color(ink.faint)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(hud(route).font_weight(FontWeight::BOLD))
                            .when(!note, |d| d.child(tag(m.kind.label(), m.kind == MessageKind::Human, cx))),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_sm()
                            .when(note, |d| d.text_color(ink.muted))
                            .child(m.text.clone()),
                    ),
            )
    });
    let none = team.messages.is_empty().then(|| {
        empty("Nada ainda.", "As conversas entre os agents aparecem aqui quando a equipe começar.", cx)
    });
    div().id("team-log").size_full().overflow_y_scroll().children(none).children(lines)
}
