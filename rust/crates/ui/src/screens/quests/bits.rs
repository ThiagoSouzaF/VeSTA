//! Peças que a lista e o detalhe repetem.

use gpui_kit::{prelude::FluentBuilder, *};
use vesta_contract::quests::{Progress, Quest, QuestStatus};

use crate::{format::plural, kit::tag, paint, theme::ActiveInk};

/// Em tinta cheia só o que anda ou pede a pessoa.
pub fn status_tag(quest: &Quest, cx: &App) -> Div {
    if quest.planning_running() {
        return tag("planejando", true, cx);
    }
    let loud = matches!(quest.status, QuestStatus::Running | QuestStatus::Paused | QuestStatus::Failed);
    tag(quest.status.name(), loud, cx)
}

/// A barra das etapas feitas. Com alguma etapa com problema, o resto aparece hachurado.
pub fn progress_bar(p: Progress, cx: &App) -> Div {
    let ink = cx.ink();
    let part = if p.total == 0 { 0. } else { p.done as f32 / p.total as f32 };
    div()
        .flex()
        .h(px(8.))
        .border_1()
        .border_color(ink.line)
        .child(div().h_full().w(relative(part)).bg(ink.ink))
        .when(p.errors > 0, |d| d.child(paint::hatch(ink.ink).h_full().flex_1()))
}

/// "2 de 5 etapas · 1 rodando · 1 com problema".
pub fn progress_text(p: Progress) -> String {
    if p.total == 0 {
        return "Sem etapas ainda".into();
    }
    let mut text = format!("{} de {}", p.done, plural(p.total, "etapa", "etapas"));
    if p.running > 0 {
        text += &format!(" · {} rodando", p.running);
    }
    if p.errors > 0 {
        text += &format!(" · {} com problema", p.errors);
    }
    text
}
