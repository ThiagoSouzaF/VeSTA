//! A proposta esperando: o que muda, as lições, as diferenças, o teste e o sim ou não.

use gpui_kit::{prelude::FluentBuilder, *};
use vesta_contract::refine::*;

use super::{RefineScreen, diff, trial};
use crate::{
    bridge::notify,
    format::{moment, plural},
    kit::{button, button_off, hud, panel, section, warning},
    theme::ActiveInk,
};

/// A proposta com as diferenças já calculadas: não se recalcula a cada desenho.
pub struct Shown {
    proposal: Proposal,
    lines: Vec<DiffLine>,
    added: usize,
    removed: usize,
    hidden: bool,
}

/// Uma lição que fica, entra (`+`) ou sai (`−`).
fn lesson(mark: &'static str, text: &str, cx: &App) -> Div {
    let ink = cx.ink();
    div().flex().gap_2().text_sm().child(div().w(px(12.)).flex_none().text_color(ink.ink).child(mark)).child(
        div()
            .flex_1()
            .min_w_0()
            .when(mark == "−", |d| d.line_through().text_color(ink.muted))
            .child(text.to_owned()),
    )
}

fn lessons(new: &[String], current: &[String], cx: &App) -> Div {
    let kept = new.iter().map(|l| lesson(if current.contains(l) { "•" } else { "+" }, l, cx));
    let gone = current.iter().filter(|l| !new.contains(l)).map(|l| lesson("−", l, cx));
    let title = format!("Lições aprovadas: passam a ser {}", new.len());
    div().flex().flex_col().gap_1().child(section(&title, cx)).children(kept.chain(gone))
}

impl RefineScreen {
    pub(super) fn show_proposal(&mut self, proposal: Option<Proposal>) {
        // Um teste em andamento recarrega a proposta a cada passo: a escolha de esconder continua.
        let hidden = self.proposal.as_ref().is_some_and(|s| s.hidden);
        self.proposal = proposal.map(|proposal| {
            let diff = line_diff(&proposal.current, &proposal.text);
            let (added, removed) = diff_stats(&diff);
            Shown { lines: diff_hunks(&diff, 3), added, removed, hidden, proposal }
        });
    }

    fn actions(&self, shown: &Shown, cx: &Context<Self>) -> Div {
        let test = shown.proposal.meta.test.as_ref();
        let testing = test.is_some_and(|t| t.status == TrialStatus::Running);
        let toggle = if shown.hidden { "Ver diferenças" } else { "Esconder diferenças" };
        let toggle = button("toggle-diff", toggle, false, cx).on_click(cx.listener(|this, _, _, cx| {
            if let Some(shown) = &mut this.proposal {
                shown.hidden = !shown.hidden;
                cx.notify();
            }
        }));
        let trial = match &self.target {
            Target::Skill { name } => {
                let name = name.clone();
                let label = match test {
                    _ if testing => "Testando…",
                    Some(_) => "Testar de novo",
                    None => "Testar",
                };
                Some(if testing || self.busy {
                    button_off(label, cx).into_any_element()
                } else {
                    button("test-proposal", label, false, cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let test =
                                TestProposal { name: name.clone(), provider: None, model: String::new() };
                            this.change(test, cx, |_, _, _| {});
                        }))
                        .into_any_element()
                })
            }
            Target::Agent { .. } => None,
        };
        let (discard, apply) = if self.busy {
            (button_off("Descartar", cx).into_any_element(), button_off("Aplicar", cx).into_any_element())
        } else {
            let discard =
                button("discard-proposal", "Descartar", false, cx).on_click(cx.listener(|this, _, _, cx| {
                    let discard = DiscardProposal(this.target.clone());
                    this.change(discard, cx, |_, _, cx| notify("Proposta descartada.", cx));
                }));
            let apply =
                button("apply-proposal", "Aplicar", true, cx).on_click(cx.listener(|this, _, _, cx| {
                    let apply = ApplyProposal(this.target.clone());
                    this.change(apply, cx, |_, _, cx| {
                        notify("Refino aplicado. A versão anterior ficou em Versões.", cx)
                    });
                }));
            (discard.into_any_element(), apply.into_any_element())
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(toggle)
            .children(trial)
            .child(div().flex_1())
            .child(discard)
            .child(apply)
    }

    pub(super) fn proposal_panel(&self, shown: &Shown, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let meta = &shown.proposal.meta;
        let title =
            if meta.from == "auto" { "Proposta da revisão automática" } else { "Proposta de refino" };
        let summary = format!(
            "{} · {} · entram {}, saem {}",
            meta.provider.name(),
            moment(meta.at),
            plural(shown.added, "linha", "linhas"),
            shown.removed
        );
        let changes = meta
            .changes
            .iter()
            .map(|c| div().flex().gap_2().child("–").child(div().flex_1().min_w_0().child(c.clone())));
        panel(cx)
            .border_color(ink.ink)
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_baseline()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(rems(1.25))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink.ink)
                            .child(title),
                    )
                    .child(hud(summary).text_color(ink.muted)),
            )
            .child(div().flex().flex_col().gap_1().children(changes))
            .when(!meta.warnings.is_empty(), |d| {
                d.child(warning(format!("A verificação avisou: {}", meta.warnings.join("; ")), cx))
            })
            .when_some(shown.proposal.lessons.as_deref(), |d, new| {
                d.child(lessons(new, &shown.proposal.current_lessons, cx))
            })
            .when(!shown.hidden, |d| d.child(diff::view(&shown.lines, cx)))
            .when_some(meta.test.as_ref(), |d, test| d.child(trial::view(test, cx)))
            .child(self.actions(shown, cx))
    }
}
