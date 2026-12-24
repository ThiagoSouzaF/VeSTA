//! As linhas que a proposta tira (riscadas) e põe (em tinta cheia).

use gpui_kit::{prelude::FluentBuilder, *};
use vesta_contract::refine::{DiffLine, DiffOp};

use crate::theme::{ActiveInk, MONO};

pub fn view(lines: &[DiffLine], cx: &App) -> impl IntoElement {
    let ink = cx.ink();
    let rows = lines.iter().map(|line| {
        if line.op == DiffOp::Gap {
            let text = format!("··· {} ···", line.text);
            return div().w_full().py_1().text_center().text_color(ink.faint).child(text);
        }
        let mark = match line.op {
            DiffOp::Added => "+",
            DiffOp::Removed => "−",
            _ => "",
        };
        // Uma linha vazia precisa de um espaço para ter altura.
        let text = if line.text.is_empty() { " ".to_owned() } else { line.text.clone() };
        div()
            .flex()
            .w_full()
            .px_2()
            .when(line.op == DiffOp::Added, |d| d.bg(ink.ink).text_color(ink.paper))
            .when(line.op == DiffOp::Removed, |d| d.bg(ink.hover).text_color(ink.muted))
            .child(div().w(px(16.)).flex_none().child(mark))
            .child(
                div().flex_1().min_w_0().when(line.op == DiffOp::Removed, |d| d.line_through()).child(text),
            )
    });
    div()
        .id("refine-diff")
        .w_full()
        .max_h(px(440.))
        .overflow_y_scroll()
        .py_2()
        .bg(ink.bg)
        .border_1()
        .border_color(ink.border)
        .font_family(MONO)
        .text_size(rems(0.8))
        .children(rows.collect::<Vec<_>>())
}
