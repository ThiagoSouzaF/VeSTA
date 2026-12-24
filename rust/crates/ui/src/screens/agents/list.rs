//! A lista de agents e o que aparece quando ainda não há nenhum.

use gpui_kit::{TestSupportExt, prelude::FluentBuilder, *};
use vesta_contract::agents::{Agent, AgentInput, describe_schedule};

use super::{AgentsScreen, templates, words};
use crate::{
    kit::{empty, hud, panel, tag},
    theme::ActiveInk,
};

impl AgentsScreen {
    pub(super) fn list(&self, cx: &Context<Self>) -> impl IntoElement {
        let rows: Vec<_> = self.agents.iter().flatten().map(|a| self.row(a, cx).into_any_element()).collect();
        panel(cx)
            .w(relative(0.38))
            .min_w(px(240.))
            .flex_none()
            .h_full()
            .child(div().id("agent-list").size_full().overflow_y_scroll().children(rows))
    }

    fn row(&self, agent: &Agent, cx: &Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let now = vesta_contract::now();
        let status = words::status_of(agent, &self.around.waiting);
        let active = self.selected(cx).as_deref() == Some(&agent.id);
        let id = agent.id.clone();
        let who = format!("{} · {}", agent.provider.name(), describe_schedule(&agent.schedule));
        let last = agent.runs.first().map(|r| words::outcome_text(r).to_owned());
        let next = agent.next_run_at.filter(|_| agent.enabled);
        let fresh = self.fresh.get(&agent.id).copied().unwrap_or_default();
        let review = words::to_review(agent);
        let line = |text: String| div().truncate().text_sm().child(text);
        div()
            .id(SharedString::from(format!("agent-{}", agent.id)))
            .role(Role::Button)
            .aria_label(format!("Abrir {}", agent.name))
            .test_support()
            .flex()
            .flex_col()
            .gap_1()
            .w_full()
            .px_3()
            .py_2()
            .cursor_pointer()
            .border_b_1()
            .border_l_4()
            .border_color(ink.border)
            .when(active, |d| d.bg(ink.hover).border_color(ink.ink))
            .hover(|s| s.bg(ink.hover))
            .child(
                div().truncate().font_weight(FontWeight::BOLD).text_color(ink.ink).child(agent.name.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(tag(status.label(), status.loud(), cx))
                    .when(fresh > 0, |d| d.child(tag(format!("{fresh} por ver"), true, cx)))
                    .when(review > 0, |d| d.child(tag(format!("{review} para revisar"), false, cx))),
            )
            .child(line(who).text_color(ink.muted))
            .children(last.map(line))
            .children(next.map(|at| hud(format!("próxima {}", words::until(at, now))).text_color(ink.faint)))
            .on_click(cx.listener(move |this, _, _, cx| this.open(&id, cx)))
    }
}

/// Sem nenhum agent: três pontos de partida, que a pessoa revisa antes de criar.
pub(super) fn welcome(cx: &Context<AgentsScreen>) -> impl IntoElement {
    let ink = cx.ink();
    let starts = templates::templates().into_iter().enumerate().map(|(i, start)| {
        let label = start.name.clone();
        template(i, label, start, cx)
    });
    let frame = empty(
        "Nenhum agent ainda",
        "Comece em branco em \"Novo agent\" ou a partir de um destes. Você revisa tudo antes de criar.",
        cx,
    )
    .w_full()
    .min_h_full()
    .justify_start()
    .child(div().flex().flex_col().gap_2().w_full().max_w(px(560.)).text_color(ink.text).children(starts))
    .child(div().text_sm().child("Eles rodam com o VeSTA aberto, mesmo minimizado."));
    div().id("agent-welcome").size_full().overflow_y_scroll().child(frame)
}

fn template(i: usize, label: String, start: AgentInput, cx: &Context<AgentsScreen>) -> impl IntoElement {
    let ink = cx.ink();
    div()
        .id(("agent-template", i))
        .role(Role::Button)
        .aria_label(label.clone())
        .test_support()
        .p_3()
        .bg(ink.panel)
        .border_1()
        .border_color(ink.line)
        .cursor_pointer()
        .hover(|s| s.bg(ink.hover).border_color(ink.ink))
        .child(div().font_weight(FontWeight::BOLD).text_color(ink.ink).child(label))
        .child(hud(describe_schedule(&start.schedule)).text_color(ink.muted))
        .child(div().text_sm().child(start.prompt.clone()))
        .on_click(cx.listener(move |this, _, window, cx| this.edit(None, start.clone(), window, cx)))
}
