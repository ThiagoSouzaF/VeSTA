//! O plano: as etapas na ordem das dependências, cada uma com o que dá para fazer com ela.

use gpui_kit::{assets::IconName, prelude::FluentBuilder, *};
use vesta_contract::quests::*;

use super::{detail::Detail, order};
use crate::{
    bridge::tell,
    kit::{button, button_off, empty, hud, icon, panel, section, tag},
    nav::{self, Route},
    paint,
    theme::ActiveInk,
};

/// O quanto do resultado aparece antes de "Ver tudo".
const SNIPPET: usize = 220;

impl Detail {
    pub(super) fn plan(&self, quest: &Quest, cx: &Context<Self>) -> Div {
        let ordered = order::by_dependency(&quest.steps);
        let number = |id: &String| ordered.iter().position(|s| s.id == *id).map(|i| i + 1);
        let cards: Vec<_> = ordered
            .iter()
            .enumerate()
            .map(|(i, step)| match &self.form {
                Some((Some(id), form, _)) if *id == step.id => form.clone().into_any_element(),
                _ => {
                    let waits = step.depends_on.iter().filter_map(number).map(|n| n.to_string());
                    self.card(quest, step, i + 1, waits.collect(), cx).into_any_element()
                }
            })
            .collect();
        let none = (cards.is_empty() && self.form.is_none())
            .then(|| empty("Nenhuma etapa ainda.", "Adicione a primeira ou planeje com uma IA.", cx));
        let adding = match &self.form {
            Some((None, form, _)) => Some(form.clone().into_any_element()),
            _ if !editable(quest) => None,
            _ => Some(
                div()
                    .flex()
                    .child(if quest.steps.len() >= MAX_STEPS || quest.planning_running() {
                        button_off("Adicionar etapa", cx).into_any_element()
                    } else {
                        button("add-step", "Adicionar etapa", false, cx)
                            .on_click(cx.listener(|this, _, window, cx| this.edit(None, window, cx)))
                            .into_any_element()
                    })
                    .into_any_element(),
            ),
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section("Etapas", cx))
            .children(cards)
            .children(none)
            .children(adding)
    }

    fn card(&self, quest: &Quest, step: &Step, number: usize, waits: Vec<String>, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let model = if step.model.is_empty() { "modelo padrão" } else { &step.model };
        let mut who = format!("{} · {model} · {}", step.provider.name(), step.mode.name());
        if step.attempts > 1 {
            who += &format!(" · tentativa {}", step.attempts);
        }
        let after = if waits.is_empty() {
            "Não espera ninguém".to_owned()
        } else {
            format!("Depois de {}", waits.join(", "))
        };
        let state = step.status;
        let loud = matches!(state, StepStatus::Running | StepStatus::Error);
        // O número em tinta cheia diz que a etapa já andou.
        let filled = matches!(state, StepStatus::Done | StepStatus::Running);
        let badge = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(30.))
            .border_1()
            .border_color(ink.ink)
            .font_weight(FontWeight::BOLD)
            .when(filled, |d| d.bg(ink.ink).text_color(ink.paper))
            .child(match state {
                StepStatus::Done => icon(IconName::Check).into_any_element(),
                StepStatus::Error => icon(IconName::TriangleAlert).into_any_element(),
                _ => div().child(number.to_string()).into_any_element(),
            });
        let head = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink.ink)
                    .child(format!("{number}. {}", step.title)),
            )
            .when(step.kind == StepKind::Review, |d| d.child(tag("revisão", false, cx)))
            .child(tag(state.name(), loud, cx));
        let body = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(head)
            .child(hud(who).text_color(ink.muted))
            .child(hud(after).text_color(ink.faint))
            .child(div().text_sm().child(step.instructions.clone()))
            .children(self.result(step, cx))
            .child(self.actions(quest, step, cx));
        panel(cx)
            .flex()
            .gap_3()
            .p_4()
            .when(state == StepStatus::Running, |d| d.border_color(ink.ink))
            .when(state == StepStatus::Error, |d| {
                d.border_color(ink.ink)
                    .child(paint::hatch(ink.ink).absolute().left_0().top_0().bottom_0().w(px(5.)))
            })
            .child(badge)
            .child(body)
    }

    fn result(&self, step: &Step, cx: &Context<Self>) -> Option<Div> {
        if step.result.is_empty() {
            return None;
        }
        let ink = cx.ink();
        let open = self.open.contains(&step.id);
        let long = step.result.chars().count() > SNIPPET;
        let text = if long && !open {
            format!("{}…", step.result.chars().take(SNIPPET).collect::<String>())
        } else {
            step.result.clone()
        };
        let id = step.id.clone();
        let more = long.then(|| {
            let label = if open { "Ver menos" } else { "Ver tudo" };
            let button_id = SharedString::from(format!("result-{id}"));
            div().flex().child(button(button_id, label, false, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    if !this.open.remove(&id) {
                        this.open.insert(id.clone());
                    }
                    cx.notify();
                },
            )))
        });
        let label = if step.status == StepStatus::Error { "O que deu errado" } else { "Resultado" };
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .pl_3()
                .border_l_2()
                .border_color(ink.line)
                .child(hud(label).text_color(ink.muted))
                .child(div().text_sm().child(text))
                .children(more),
        )
    }

    fn actions(&self, quest: &Quest, step: &Step, cx: &Context<Self>) -> Div {
        let id = |what: &str| SharedString::from(format!("{what}-{}", step.id));
        let mut row = div().flex().flex_wrap().gap_2();
        if let Some(chat) = step.chat_id.clone() {
            let project = quest.project_id.clone();
            row = row.child(button(id("chat"), "Abrir chat", false, cx).on_click(move |_, _, cx| {
                nav::go(Route::Chat { chat: Some(chat.clone()), project: project.clone() }, cx)
            }));
        }
        if !editable(quest) {
            return row;
        }
        let pending = step.status == StepStatus::Pending;
        let failed = step.status == StepStatus::Error;
        let started = quest.status != QuestStatus::Draft;
        let key = |quest: &Quest, step: &Step| (quest.id.clone(), step.id.clone());
        if failed {
            let (quest, step) = key(quest, step);
            row = row.child(
                button(id("retry"), "Tentar de novo", true, cx)
                    .on_click(move |_, _, cx| tell(RetryStep { id: quest.clone(), step: step.clone() }, cx)),
            );
        }
        if started && (failed || pending) {
            let (quest, step) = key(quest, step);
            row = row.child(
                button(id("skip"), "Pular", false, cx)
                    .on_click(move |_, _, cx| tell(SkipStep { id: quest.clone(), step: step.clone() }, cx)),
            );
        }
        if failed || pending {
            let step = step.id.clone();
            row =
                row.child(button(id("edit"), "Mudar", false, cx).on_click(
                    cx.listener(move |this, _, window, cx| this.edit(Some(step.clone()), window, cx)),
                ));
        }
        if pending && quest.steps.len() > 1 {
            let (quest, step) = key(quest, step);
            row = row.child(button(id("remove"), "Remover", false, cx).on_click(move |_, _, cx| {
                tell(RemoveStep { id: quest.clone(), step: step.clone(), by: String::new() }, cx)
            }));
        }
        row
    }
}

/// Terminada, a quest não muda mais.
fn editable(quest: &Quest) -> bool {
    matches!(quest.status, QuestStatus::Draft | QuestStatus::Running | QuestStatus::Paused)
}
