//! O topo da equipe: nome, objetivo, o gasto de hoje e os controles.

use gpui_kit::{prelude::FluentBuilder, *};
use vesta_contract::{now, project::Project, teams::*};

use super::{view::TeamView, words};
use crate::{
    bridge::tell,
    format::count,
    kit::{button, button_off, confirm, hud},
    nav::{self, Route},
    theme::ActiveInk,
};

pub fn view(team: &Team, project: Option<&Project>, cx: &Context<TeamView>) -> Div {
    let ink = cx.ink();
    let working = team.members.iter().filter(|m| m.busy).count();
    let spent = team.spent_today(now());
    let budget = match team.budget {
        0 => format!("Hoje: {} tokens", count(spent)),
        max => format!("Hoje: {} de {} tokens", count(spent), count(max)),
    };
    let meter = (team.budget > 0).then(|| {
        let part = (spent as f32 / team.budget as f32).min(1.);
        div()
            .w(px(120.))
            .h(px(6.))
            .border_1()
            .border_color(ink.line)
            .child(div().h_full().w(relative(part)).bg(ink.ink))
    });
    let place = project.map_or("Projeto removido", |p| p.name.as_str());
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                // Espaço para os botões de voltar e avançar da casca.
                .pr(px(64.))
                .child(
                    button("all-teams", "Equipes", false, cx)
                        .on_click(|_, _, cx| nav::go(Route::Teams(None), cx)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(rems(1.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink.ink)
                        .child(team.name.clone()),
                )
                .child(words::status_tag(team, cx)),
        )
        .child(
            div()
                .w_full()
                .max_h(px(40.))
                .overflow_hidden()
                .text_sm()
                .text_color(ink.muted)
                .child(format!("{place} · {}", team.goal)),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(controls(team, cx))
                .child(div().flex_1())
                .child(hud(format!("{working} trabalhando · {} agents", team.members.len())))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(hud(budget).text_color(ink.muted))
                        .children(meter),
                ),
        )
}

fn controls(team: &Team, cx: &Context<TeamView>) -> Div {
    let running = team.status == TeamStatus::Running;
    let busy = team.busy();
    let id = team.id.clone();
    let main = if running {
        button("pause-team", "Pausar", false, cx).on_click(move |_, _, cx| tell(PauseTeam(id.clone()), cx))
    } else {
        let fresh = team.messages.iter().all(|m| m.kind == MessageKind::Note);
        let label = if fresh { "Começar" } else { "Continuar" };
        button("start-team", label, true, cx).on_click(move |_, _, cx| tell(StartTeam(id.clone()), cx))
    };
    let id = team.id.clone();
    let stop = (running || team.status == TeamStatus::Paused || busy).then(|| {
        button("stop-team", "Parar todos", false, cx).on_click(move |_, _, cx| tell(StopTeam(id.clone()), cx))
    });
    // Com um turno em andamento o serviço não deixa mudar nem apagar.
    let edit = if busy {
        button_off("Editar", cx).into_any_element()
    } else {
        button("edit-team", "Editar", false, cx)
            .on_click(cx.listener(|this, _, window, cx| this.edit(window, cx)))
            .into_any_element()
    };
    let id = team.id.clone();
    let delete = if busy {
        button_off("Excluir", cx).into_any_element()
    } else {
        button("delete-team", "Excluir", false, cx)
            .on_click(move |_, window, cx| {
                let id = id.clone();
                confirm(
                    "Excluir esta equipe?",
                    "Os chats voltam para Conversas, as pastas dos agents são apagadas e as branches ficam no projeto.",
                    "Excluir",
                    window,
                    cx,
                    move |cx| {
                        tell(DeleteTeam(id), cx);
                        nav::replace(Route::Teams(None), cx);
                    },
                );
            })
            .into_any_element()
    };
    div().flex().gap_2().child(main).when_some(stop, |d, stop| d.child(stop)).child(edit).child(delete)
}
