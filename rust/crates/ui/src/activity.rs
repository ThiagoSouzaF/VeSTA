//! O que a IA fez para responder: uma linha de resumo que abre a lista.

use gpui_kit::{TestSupportExt, assets::IconName, prelude::FluentBuilder, *};
use vesta_contract::chat::{Activity, Message, Subagent, TaskStatus};

use crate::{
    format::plural,
    kit::{hud, icon},
    paint,
    theme::{ActiveInk, MONO},
};

/// Linhas mostradas de uma vez: uma resposta pode ter centenas de atividades.
const MAX_ROWS: usize = 60;

pub fn list(message: &Message, open: bool, toggle: impl Fn(&mut App) + 'static, cx: &App) -> Option<Div> {
    if message.activities.is_empty() && message.subagents.is_empty() {
        return None;
    }
    let ink = cx.ink();
    let live = latest_running(message);
    let header = div()
        .id(SharedString::from(format!("activity-{}", message.id)))
        .role(Role::Button)
        .aria_label("Atividades da resposta")
        .test_support()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .cursor_pointer()
        .hover(|s| s.bg(ink.hover))
        .child(icon(if open { IconName::ChevronDown } else { IconName::ChevronRight }).text_color(ink.muted))
        .child(hud(summary(message)).flex_none())
        .children(live.map(|label| div().truncate().text_sm().text_color(ink.muted).child(label)))
        .on_click(move |_, _, cx| toggle(cx));
    let panel = div().relative().bg(ink.panel).border_1().border_color(ink.border).child(header);
    Some(if open { panel.child(rows(message, cx)) } else { panel })
}

fn rows(message: &Message, cx: &App) -> impl IntoElement {
    let ink = cx.ink();
    let hidden = message.activities.len().saturating_sub(MAX_ROWS);
    let dropped = hidden + message.activities_dropped as usize;
    div()
        .border_t_1()
        .border_color(ink.border)
        .py_1()
        .when(dropped > 0, |d| {
            d.child(
                hud(format!("+ {}", plural(dropped, "anterior", "anteriores"))).px_3().text_color(ink.faint),
            )
        })
        .children(message.activities[hidden..].iter().map(|a| line(a, 0, cx)))
        .children(message.subagents.iter().map(|s| subagent(s, cx)))
}

fn subagent(subagent: &Subagent, cx: &App) -> impl IntoElement {
    let label = if subagent.label.is_empty() { "Subagente" } else { &subagent.label };
    let hidden = subagent.steps.len().saturating_sub(MAX_ROWS);
    div()
        .child(entry(IconName::Bot, label, &subagent.subagent_type, subagent.status, 0, cx))
        .children(subagent.steps[hidden..].iter().map(|step| line(step, 1, cx)))
}

fn line(activity: &Activity, depth: usize, cx: &App) -> Div {
    let name = match activity.kind.as_deref() {
        Some("command") => IconName::Terminal,
        Some("file") => IconName::FileText,
        Some("search") => IconName::Search,
        Some("web") => IconName::Globe,
        _ => IconName::Wrench,
    };
    let label = activity.title.as_deref().unwrap_or(&activity.label);
    let status = if activity.detached { TaskStatus::Stopped } else { activity.status };
    entry(name, label, activity.detail.as_deref().unwrap_or_default(), status, depth, cx)
}

fn entry(name: IconName, label: &str, detail: &str, status: TaskStatus, depth: usize, cx: &App) -> Div {
    let ink = cx.ink();
    // Só a primeira linha: um comando longo não pode empurrar o resto.
    let detail = detail.lines().next().unwrap_or_default().to_owned();
    div()
        .flex()
        .items_center()
        .gap_2()
        .py(px(3.))
        .pr_3()
        .pl(px(12. + 22. * depth as f32))
        .child(icon(name).size(px(14.)).text_color(ink.muted))
        .child(div().flex_none().max_w(relative(0.5)).truncate().text_sm().child(label.to_owned()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_family(MONO)
                .text_color(ink.faint)
                .child(detail),
        )
        .child(match status {
            TaskStatus::Running => div().size(px(8.)).bg(ink.ink).into_any_element(),
            TaskStatus::Done => icon(IconName::Check).size(px(13.)).text_color(ink.muted).into_any_element(),
            TaskStatus::Stopped => {
                icon(IconName::Square).size(px(12.)).text_color(ink.faint).into_any_element()
            }
            TaskStatus::Error => paint::hatch(ink.ink).size(px(12.)).into_any_element(),
        })
}

fn latest_running(message: &Message) -> Option<String> {
    let label = |a: &Activity| a.title.clone().unwrap_or_else(|| a.label.clone());
    let running = |a: &&Activity| a.status == TaskStatus::Running && !a.detached;
    message.activities.iter().rev().find(running).map(label)
}

/// "3 comandos · 2 ferramentas · 1 subagente".
fn summary(message: &Message) -> String {
    let commands = message.activities.iter().filter(|a| a.kind.as_deref() == Some("command")).count();
    let tools = message.activities.len() - commands;
    [
        (message.subagents.len(), "subagente", "subagentes"),
        (commands, "comando", "comandos"),
        (tools, "ferramenta", "ferramentas"),
    ]
    .into_iter()
    .filter(|(n, ..)| *n > 0)
    .map(|(n, one, many)| plural(n, one, many))
    .collect::<Vec<_>>()
    .join(" · ")
}
