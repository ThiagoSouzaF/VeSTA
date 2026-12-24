//! Os limites da equipe no formulário: quantos ao mesmo tempo, tokens, turnos e a memória.

use gpui_kit::*;
use vesta_contract::teams::{DEFAULT_BUDGET, DEFAULT_TURNS};

use super::form::TeamForm;
use crate::{
    format::count,
    kit::{field, picker, segmented},
};

impl TeamForm {
    pub(super) fn limits(&self, cx: &Context<Self>) -> Div {
        let this = cx.entity();
        let numbers = [(1, "1"), (2, "2"), (3, "3"), (4, "4")];
        let parallel = segmented("team-parallel", &numbers, self.max_parallel, cx, move |n, _, cx| {
            this.update(cx, |this, cx| (this.max_parallel = n, cx.notify()).1);
        });
        let this = cx.entity();
        let mut budgets: Vec<(u64, SharedString)> = vec![
            (500_000, "500 mil".into()),
            (DEFAULT_BUDGET, "2 milhões".into()),
            (5_000_000, "5 milhões".into()),
            (0, "Sem teto".into()),
        ];
        if budgets.iter().all(|b| b.0 != self.budget) {
            budgets.push((self.budget, count(self.budget).into()));
        }
        let budget = picker("team-budget", budgets, &self.budget, cx, move |budget, _, cx| {
            this.update(cx, |this, cx| (this.budget = budget, cx.notify()).1);
        });
        let this = cx.entity();
        let mut turns: Vec<u32> = vec![10, 20, DEFAULT_TURNS, 80, 200];
        if !turns.contains(&self.max_turns) {
            turns.push(self.max_turns);
        }
        let turns = turns.into_iter().map(|n| (n, format!("{n} turnos").into())).collect();
        let turns = picker("team-turns", turns, &self.max_turns, cx, move |turns, _, cx| {
            this.update(cx, |this, cx| (this.max_turns = turns, cx.notify()).1);
        });
        let this = cx.entity();
        let choices = [(true, "Usar"), (false, "Não usar")];
        let memory = segmented("team-memory", &choices, self.memory, cx, move |memory, _, cx| {
            this.update(cx, |this, cx| (this.memory = memory, cx.notify()).1);
        });
        div()
            .flex()
            .flex_wrap()
            .gap_4()
            .child(field("Ao mesmo tempo", parallel, cx))
            .child(field("Teto de tokens por dia", budget, cx))
            .child(field("Por rodada", turns, cx))
            .child(field("Memória do VeSTA", memory, cx))
    }
}
