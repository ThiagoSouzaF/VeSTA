//! A tela de um chat que ainda não começou.

use gpui_kit::{TestSupportExt, prelude::FluentBuilder, *};

use super::composer::Composer;
use crate::{
    kit::{chapter, hard_shadow, hud, portrait},
    paint,
    theme::ActiveInk,
};

pub fn view(composer: &Entity<Composer>, cx: &App) -> impl IntoElement {
    let ink = cx.ink();
    let current = composer.read(cx).chat.provider;
    let options = composer.read(cx).connections.iter().filter(|c| c.exe.is_some()).map(|c| c.provider);
    let cards: Vec<_> = options
        .map(|provider| {
            let active = provider == current;
            let composer = composer.clone();
            div()
                .id(provider.id())
                .role(Role::Button)
                .aria_label(provider.name())
                .test_support()
                .w(px(170.))
                .p_4()
                .bg(ink.panel)
                .border_1()
                .border_color(if active { ink.ink } else { ink.border })
                .when(active, |d| d.shadow(hard_shadow(ink.ink, 4.)))
                .cursor_pointer()
                .child(div().font_weight(FontWeight::BOLD).text_color(ink.ink).child(provider.name()))
                .child(hud(if active { "escolhida" } else { "disponível" }).text_color(ink.faint))
                .on_click(move |_, _, cx| composer.update(cx, |c, cx| c.set_provider(provider, cx)))
        })
        .collect();
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_5()
        .child(
            div().flex().items_center().gap_5().child(portrait("idle", 120., cx)).child(
                div()
                    .px_4()
                    .py_3()
                    .bg(ink.ink)
                    .text_color(ink.paper)
                    .font_weight(FontWeight::BOLD)
                    .shadow(hard_shadow(ink.line, 4.))
                    .child("Qual será a ideia de hoje?"),
            ),
        )
        .child(chapter(1, "Novo chat", cx))
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .text_size(rems(2.6))
                .line_height(relative(1.15))
                .font_weight(FontWeight::BOLD)
                .text_color(ink.ink)
                .child("Muitas inteligências.")
                .child(
                    div()
                        .relative()
                        .px_3()
                        .text_color(ink.paper)
                        .child(paint::cut(ink.ink, None))
                        .child(div().relative().child("Um só centro.")),
                ),
        )
        .child(div().flex().flex_wrap().justify_center().gap_4().children(cards))
}
