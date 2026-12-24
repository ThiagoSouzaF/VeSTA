//! Como o alvo andou desde a última revisão: usos, correções, erros.

use gpui_kit::*;
use vesta_contract::refine::{Signals, Target};

use super::RefineScreen;
use crate::{
    format::plural,
    kit::{hud, panel},
    theme::ActiveInk,
};

impl RefineScreen {
    pub(super) fn signals(&self, cx: &App) -> Div {
        let ink = cx.ink();
        let text = match self.signals {
            None => "Contando os sinais…".into(),
            Some(s) => {
                let line = line(&self.target, &s);
                match (line.is_empty(), s.since) {
                    (true, _) => "Nada novo desde a última revisão.".into(),
                    (false, 0) => format!("Até agora: {line}."),
                    (false, _) => format!("Desde a última revisão: {line}."),
                }
            }
        };
        panel(cx)
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .child(hud("Sinais").flex_none().text_color(ink.muted))
            .child(div().flex_1().min_w_0().child(text))
    }
}

/// Os sinais numa linha; vazio quando não há nada.
pub fn line(target: &Target, s: &Signals) -> String {
    let n = |v: u32, one: &str, many: &str| (v > 0).then(|| plural(v as usize, one, many));
    let parts = match target {
        Target::Skill { .. } => vec![
            n(s.uses, "uso", "usos"),
            n(s.corrections, "correção", "correções"),
            n(s.errors, "erro", "erros"),
        ],
        Target::Agent { .. } => vec![
            n(s.uses, "execução", "execuções"),
            n(s.errors, "falha", "falhas"),
            n(s.corrections, "correção", "correções"),
            n(s.pending, "lição esperando", "lições esperando"),
        ],
    };
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}
