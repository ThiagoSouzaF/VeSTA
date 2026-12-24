//! Como uma mensagem aparece.

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme,
        text::{TextView, TextViewStyle},
    },
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    chat::{Message, Role as Author, TurnStatus},
    files::ShowDiagrams,
};

use super::{attached, permission, thread::Thread};
use crate::{
    activity,
    bridge::tell,
    format::{count, when},
    kit::{button, hud, icon_button, warning},
    paint,
    theme::ActiveInk,
    zoom::zoomed,
};

const COLUMN: f32 = 820.;

pub fn row(chat: &str, message: &Message, open: bool, thread: &Entity<Thread>, cx: &App) -> AnyElement {
    let content = match message.role {
        Author::User => asked(chat, message, cx).into_any_element(),
        Author::Assistant => answered(message, open, thread, cx).into_any_element(),
    };
    div()
        .w_full()
        .flex()
        .justify_center()
        .px_6()
        .py_3()
        .child(div().w_full().max_w(px(COLUMN)).child(zoomed(content, cx)))
        .into_any_element()
}

/// O que a pessoa escreveu: um balão invertido à direita.
fn asked(chat: &str, message: &Message, cx: &App) -> impl IntoElement {
    let ink = cx.ink();
    let files = message.attachments();
    let text = (!message.text.is_empty()).then(|| {
        div()
            .relative()
            .max_w(relative(0.8))
            .px_4()
            .py(px(10.))
            .text_color(ink.paper)
            .child(paint::cut(ink.ink, None))
            .child(div().relative().child(message.text.clone()))
    });
    div()
        .flex()
        .flex_col()
        .items_end()
        .gap_2()
        .when(!files.is_empty(), |d| d.child(attached::sent(chat, &files, cx)))
        .children(text)
}

fn answered(message: &Message, open: bool, thread: &Entity<Thread>, cx: &App) -> impl IntoElement {
    let ink = cx.ink();
    let running = message.status == TurnStatus::Running;
    let (id, screen) = (message.id.clone(), thread.clone());
    let toggle = move |cx: &mut App| screen.update(cx, |thread, cx| thread.toggle(&id, cx));
    let quiet = message.text.is_empty() && message.activities.is_empty() && message.subagents.is_empty();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .gap_2()
                .text_color(ink.faint)
                .child(
                    hud(message.provider.map_or("IA", |p| p.name()))
                        .text_color(ink.ink)
                        .font_weight(FontWeight::BOLD),
                )
                .child(hud(&message.model)),
        )
        .children(activity::list(message, open, toggle, cx))
        .children(message.permissions.iter().map(|p| permission::card(p, cx)))
        .when(!message.text.is_empty(), |d| d.child(markdown(message, cx)))
        .when(!running, |d| d.children(diagrams(message, cx)))
        .when(running && quiet, |d| d.child(hud("Pensando…").text_color(ink.muted)))
        .children(message.error.as_ref().map(|error| warning(error.clone(), cx)))
        .when(message.status == TurnStatus::Cancelled, |d| d.child(hud("Interrompida").text_color(ink.muted)))
        .when(!running, |d| d.child(footer(message, cx)))
}

fn markdown(message: &Message, cx: &App) -> impl IntoElement {
    let ink = cx.ink();
    let code = StyleRefinement::default().bg(ink.panel).border_1().border_color(ink.border).p_3();
    let style = TextViewStyle { is_dark: cx.theme().is_dark(), ..Default::default() }
        .code_block(code)
        .inline_code(HighlightStyle { background_color: Some(ink.hover), ..Default::default() });
    TextView::markdown(SharedString::from(format!("text-{}", message.id)), message.text.clone())
        .style(style)
        .selectable(true)
}

/// Um diagrama aparece como código; desenhado, ele abre no navegador.
fn diagrams(message: &Message, cx: &App) -> Option<impl IntoElement> {
    let sources = mermaid(&message.text);
    let label = if sources.len() > 1 { "Ver os diagramas" } else { "Ver o diagrama" };
    let id = SharedString::from(format!("diagram-{}", message.id));
    let show = move |sources: Vec<String>| {
        button(id, label, false, cx).on_click(move |_, _, cx| tell(ShowDiagrams(sources.clone()), cx))
    };
    (!sources.is_empty()).then(|| div().flex().child(show(sources)))
}

fn mermaid(text: &str) -> Vec<String> {
    let blocks = text.split("```mermaid\n").skip(1);
    blocks.filter_map(|rest| Some(rest.split_once("\n```")?.0.to_owned())).collect()
}

fn footer(message: &Message, cx: &App) -> impl IntoElement {
    let text = message.text.clone();
    let tokens = message.usage.map(|u| format!("{} tokens", count(u.total()))).unwrap_or_default();
    div()
        .flex()
        .items_center()
        .gap_3()
        .text_color(cx.ink().faint)
        .child(
            icon_button(
                SharedString::from(format!("copy-{}", message.id)),
                IconName::Copy,
                "Copiar resposta",
                cx,
            )
            .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))),
        )
        .child(hud(when(message.ended_at.unwrap_or(message.created_at))))
        .child(hud(tokens))
}

#[cfg(test)]
mod tests {
    use super::mermaid;

    #[test]
    fn only_finished_mermaid_blocks_are_diagrams() {
        let text = "a\n```mermaid\ngraph TD\nA-->B\n```\nb\n```rust\nx\n```\n```mermaid\npela metade";
        assert_eq!(mermaid(text), ["graph TD\nA-->B"]);
    }
}
