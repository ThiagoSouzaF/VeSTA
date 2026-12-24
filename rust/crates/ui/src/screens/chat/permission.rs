//! O cartão em que a IA pede licença para agir.

use gpui_kit::{prelude::FluentBuilder, *};
use vesta_contract::chat::{AnswerPermission, Decision, Permission, PermissionStatus};

use crate::{
    bridge::tell,
    kit::{button, hard_shadow, hud},
    paint,
    theme::{ActiveInk, MONO},
};

pub fn card(permission: &Permission, cx: &App) -> impl IntoElement {
    let ink = cx.ink();
    let pending = permission.status == PermissionStatus::Pending;
    let what = if permission.command.is_empty() { &permission.detail } else { &permission.command };
    let who = if permission.subagent.is_empty() { permission.provider.name() } else { &permission.subagent };
    div()
        .flex()
        .bg(ink.panel)
        .border_1()
        .border_color(if pending { ink.ink } else { ink.border })
        .when(pending, |d| d.shadow(hard_shadow(ink.line, 4.)))
        .when(pending, |d| d.child(paint::hatch(ink.ink).w(px(8.)).flex_none()))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap_2()
                .p_3()
                .child(hud(format!("{who} · {}", status(permission.status))).text_color(ink.muted))
                .child(
                    div().font_weight(FontWeight::MEDIUM).text_color(ink.ink).child(permission.title.clone()),
                )
                .when(!what.is_empty(), |d| {
                    d.child(
                        div()
                            .id(SharedString::from(format!("what-{}", permission.id)))
                            .max_h(px(180.))
                            .overflow_y_scroll()
                            .p_2()
                            .bg(ink.bg)
                            .text_sm()
                            .font_family(MONO)
                            .child(what.clone()),
                    )
                })
                .when(pending, |d| d.child(choices(permission, cx))),
        )
}

fn choices(permission: &Permission, cx: &App) -> impl IntoElement {
    let choice = |name: &str, label: &'static str, decision, solid| {
        let id = permission.id.clone();
        button(SharedString::from(format!("{name}-{id}")), label, solid, cx)
            .on_click(move |_, _, cx| tell(AnswerPermission { id: id.clone(), decision }, cx))
    };
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(choice("once", "Permitir", Decision::Once, true))
        .child(choice("always", "Sempre neste chat", Decision::Always, false))
        .child(choice("deny", "Negar", Decision::Deny, false))
        .child(
            div().text_xs().text_color(cx.ink().faint).child(format!("Sempre libera {}.", permission.rule)),
        )
}

fn status(status: PermissionStatus) -> &'static str {
    match status {
        PermissionStatus::Pending => "pede permissão",
        PermissionStatus::Allowed => "permitido",
        PermissionStatus::Always => "sempre permitido",
        PermissionStatus::Auto => "liberado antes",
        PermissionStatus::Denied => "negado",
        PermissionStatus::Cancelled => "interrompido",
        PermissionStatus::Expired => "expirou",
    }
}
