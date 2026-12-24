//! O teste de uma proposta de skill: o passo enquanto roda; depois, quem venceu cada pedido (o juiz não sabia qual
//! resposta era qual) e quantas vezes a descrição faz a IA escolher certo.

use gpui_kit::*;
use vesta_contract::refine::{Trial, TrialStatus, Triggers, Winner, Wins};

use crate::{
    kit::{section, tag, warning},
    theme::ActiveInk,
};

fn verdict(wins: Wins) -> String {
    let total = wins.proposta + wins.atual + wins.empate;
    match (total, wins.proposta.cmp(&wins.atual)) {
        (0, _) => "O juiz não decidiu nenhum pedido.".into(),
        (_, std::cmp::Ordering::Greater) => {
            format!("A proposta saiu melhor em {} de {total}.", wins.proposta)
        }
        (_, std::cmp::Ordering::Less) => format!("A versão em uso saiu melhor em {} de {total}.", wins.atual),
        _ => format!("Empate entre as duas versões ({total} pedidos)."),
    }
}

fn routing(t: &Triggers) -> String {
    let mut text = if t.same {
        format!(
            "Descrição (a proposta não muda): a IA escolheria a skill certo em {} de {} pedidos.",
            t.atual, t.total
        )
    } else {
        format!(
            "Descrição: a IA escolheria certo em {} de {} pedidos com a atual e {} de {} com a proposta.",
            t.atual, t.total, t.proposta, t.total
        )
    };
    let missed: Vec<String> = t
        .misses
        .iter()
        .filter(|m| !m.proposta)
        .map(|m| format!("\"{}\" ({})", m.pedido, if m.deve { "devia usar" } else { "não devia usar" }))
        .collect();
    if !missed.is_empty() {
        let who = if t.same { "Errou" } else { "Com a proposta, errou" };
        text = format!("{text} {who}: {}.", missed.join("; "));
    }
    text
}

pub fn view(trial: &Trial, cx: &App) -> Div {
    let ink = cx.ink();
    match trial.status {
        TrialStatus::Running => {
            let step = if trial.step.is_empty() { "começando" } else { &trial.step };
            warning(format!("Testando com {}: {step}…", trial.provider.name()), cx)
        }
        TrialStatus::Error => warning(format!("O teste falhou: {}", trial.error), cx),
        TrialStatus::Done => {
            let cases =
                trial.cases.iter().map(|case| {
                    let (winner, solid) = match case.winner {
                        Winner::Proposta => ("proposta", true),
                        Winner::Atual => ("em uso", false),
                        Winner::Empate => ("empate", false),
                    };
                    div()
                        .flex()
                        .items_start()
                        .gap_3()
                        .py_2()
                        .border_t_1()
                        .border_color(ink.border)
                        .child(div().w(px(76.)).flex_none().flex().child(tag(winner, solid, cx)))
                        .child(
                            div().flex_1().min_w_0().child(div().w_full().child(case.pedido.clone())).child(
                                div().w_full().text_sm().text_color(ink.muted).child(case.motivo.clone()),
                            ),
                        )
                });
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(section("Teste às cegas", cx))
                .child(div().font_weight(FontWeight::BOLD).text_color(ink.ink).child(verdict(trial.wins)))
                .children(cases)
                .children(trial.triggers.as_ref().map(|t| div().w_full().text_sm().child(routing(t))))
        }
    }
}
