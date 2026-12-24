//! O que uma IA espera em segundo plano, com o que a pessoa pode fazer sobre isso.

use gpui_kit::{assets::IconName, *};
use vesta_contract::chat::{Following, StopChat, StopTask};

use crate::{
    bridge::tell,
    format::{plural, until},
    kit::{button, hud, icon},
    theme::{ActiveInk, MONO},
};

pub fn bar(following: &Following, cx: &App) -> Div {
    let ink = cx.ink();
    let chat = following.chat.clone();
    let count = plural(following.tasks.len(), "processo", "processos");
    let leave = button(id("leave", &chat), "Parar de acompanhar", false, cx)
        .on_click(move |_, _, cx| tell(StopChat(chat.clone()), cx));
    let head = div()
        .flex()
        .items_center()
        .gap_2()
        .child(icon(IconName::Eye).text_color(ink.muted))
        .child(hud(format!("Acompanhando {count} em segundo plano")).font_weight(FontWeight::BOLD))
        .child(hud(format!("limite em {}", until(following.until))).flex_1().text_color(ink.faint))
        .child(leave);
    let tasks = following.tasks.iter().map(|task| {
        let label = if task.label.is_empty() { &task.task_id } else { &task.label };
        let (chat, task) = (following.chat.clone(), task.task_id.clone());
        let stop = button(id("stop", &task), "Parar processo", false, cx).on_click(move |_, _, cx| {
            tell(StopTask { chat: chat.clone(), task: task.clone() }, cx);
        });
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().truncate().text_sm().font_family(MONO).child(label.clone()))
            .child(stop)
    });
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .bg(ink.panel)
        .border_1()
        .border_color(ink.line)
        .child(head)
        .children(tasks)
}

fn id(what: &str, of: &str) -> SharedString {
    format!("{what}-{of}").into()
}
