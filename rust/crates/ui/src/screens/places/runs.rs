//! As últimas execuções de um agent num lugar.

use gpui_kit::*;
use vesta_contract::{
    agents::RunStatus,
    places::{PlaceRun, PlaceRuns},
};

use crate::{
    bridge::{notify, request},
    format::moment,
    kit::{hud, tag},
    theme::ActiveInk,
};

const SHOWN: usize = 10;

pub struct Runs {
    agent: String,
    runs: Option<Vec<PlaceRun>>,
}

impl Runs {
    pub fn new(agent: String, place: String, cx: &mut Context<Self>) -> Self {
        let runs = request(PlaceRuns { agent: agent.clone(), place: Some(place) }, cx);
        cx.spawn(async move |this, cx| {
            let runs = runs.await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.runs = Some(runs.unwrap_or_else(|error| {
                    notify(error.to_string(), cx);
                    Vec::new()
                }));
                cx.notify();
            });
        })
        .detach();
        Self { agent, runs: None }
    }

    pub fn agent(&self) -> &str {
        &self.agent
    }
}

impl Render for Runs {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let list = div().flex().flex_col().gap_2().pt_3().border_t_1().border_color(ink.border);
        let Some(runs) = &self.runs else { return list.child(hud("Lendo as execuções…")) };
        if runs.is_empty() {
            return list.child(div().text_color(ink.muted).child("Nenhuma execução gravada lá."));
        }
        list.children(runs.iter().take(SHOWN).map(|run| {
            let (label, loud) = match run.status {
                RunStatus::Running => ("rodando", true),
                RunStatus::Error => ("falhou", true),
                _ => ("ok", false),
            };
            let text = run.error.as_ref().or(run.summary.as_ref()).cloned();
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(tag(label, loud, cx))
                        .child(hud(moment(run.at)).text_color(ink.muted)),
                )
                .children(text.map(|text| div().w_full().text_sm().line_clamp(4).child(text)))
        }))
    }
}
