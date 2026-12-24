//! O quadro de tarefas, uma coluna por estado.

use gpui_kit::{prelude::FluentBuilder, *};
use vesta_contract::teams::{Column, Task, Team};

use crate::{
    kit::{hud, panel},
    theme::ActiveInk,
};

pub fn view(team: &Team, cx: &App) -> impl IntoElement {
    let columns = [Column::Todo, Column::Doing, Column::Review, Column::Done];
    let columns = columns.into_iter().map(|at| column(team, at, cx));
    div().id("team-board").size_full().overflow_y_scroll().child(div().flex().gap_3().children(columns))
}

fn column(team: &Team, at: Column, cx: &App) -> Div {
    let ink = cx.ink();
    let tasks: Vec<&Task> = team.tasks.iter().filter(|t| t.column == at).collect();
    let head = div()
        .flex()
        .justify_between()
        .pb_1()
        .border_b_2()
        .border_color(ink.ink)
        .child(hud(at.label()).font_weight(FontWeight::BOLD))
        .child(hud(tasks.len().to_string()));
    let none = tasks.is_empty().then(|| div().text_color(ink.faint).child("—"));
    let cards = tasks.into_iter().map(|task| {
        let note = (!task.note.is_empty())
            .then(|| div().w_full().text_xs().text_color(ink.muted).child(task.note.clone()));
        let detail = (!task.detail.is_empty() && task.note.is_empty()).then(|| {
            div()
                .w_full()
                .max_h(px(54.))
                .overflow_hidden()
                .text_xs()
                .text_color(ink.muted)
                .child(task.detail.clone())
        });
        panel(cx)
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .when(at == Column::Done, |d| d.opacity(0.7))
            .child(div().w_full().text_sm().text_color(ink.ink).child(task.title.clone()))
            .children(note)
            .children(detail)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(hud(&task.id).text_color(ink.faint))
                    .child(hud(team.name_of(&task.assignee))),
            )
    });
    div().flex_1().min_w_0().flex().flex_col().gap_2().child(head).children(none).children(cards)
}
