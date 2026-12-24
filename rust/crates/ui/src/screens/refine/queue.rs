//! O que está na fila: propostas esperando o sim e o que tem sinal de problema, cada um com o caminho até o refino.

use gpui_kit::*;
use vesta_contract::refine::{Candidate, Target};

use super::signals;
use crate::{
    kit::{button, panel, section, tag},
    nav::{self, Route},
    theme::{ActiveInk, MONO},
};

/// Uma proposta esperando: o alvo e o nome.
pub type Waiting = (Target, String);

fn row(index: usize, target: &Target, label: &str, detail: String, open: &'static str, cx: &App) -> Div {
    let ink = cx.ink();
    let kind = match target {
        Target::Skill { .. } => "skill",
        Target::Agent { .. } => "agent",
    };
    let route = Route::Refine(target.clone());
    let id = (open, index);
    div()
        .flex()
        .items_center()
        .gap_3()
        .py_2()
        .border_t_1()
        .border_color(ink.border)
        .child(div().w(px(56.)).flex_none().flex().child(tag(kind, false, cx)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .font_family(MONO)
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink.ink)
                        .child(label.to_owned()),
                )
                .child(div().w_full().text_sm().text_color(ink.muted).child(detail)),
        )
        .child(button(id, open, false, cx).on_click(move |_, _, cx| nav::go(route.clone(), cx)))
}

fn list(title: &str, rows: Vec<Div>, cx: &App) -> Div {
    panel(cx).flex().flex_col().gap_2().p_4().child(section(title, cx)).child(div().children(rows))
}

pub fn waiting(found: &[Waiting], cx: &App) -> Div {
    let rows = found.iter().enumerate().map(|(i, (target, label))| {
        row(i, target, label, "Proposta esperando o seu sim.".into(), "Ver proposta", cx)
    });
    list("Esperando você", rows.collect(), cx)
}

pub fn candidates(found: &[Candidate], cx: &App) -> Div {
    let rows = found
        .iter()
        .enumerate()
        .map(|(i, c)| row(i, &c.target, &c.label, signals::line(&c.target, &c.signals), "Refinar", cx));
    list("Com sinais de problema", rows.collect(), cx)
}
