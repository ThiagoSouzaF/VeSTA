//! O que o servidor de memória achou numa busca.

use gpui_kit::{assets::IconName, *};
use serde_json::Value;

use crate::{
    kit::{empty, icon_button, panel, section},
    theme::ActiveInk,
};

pub struct Hit {
    title: String,
    snippet: String,
}

/// O trecho começa com o título da página, que já aparece em cima.
fn without_heading(text: &str) -> String {
    let lines = text.lines().skip_while(|l| l.starts_with('#') || l.trim().is_empty());
    lines.collect::<Vec<_>>().join("\n")
}

/// A resposta do servidor é um JSON com `hits`. Outra coisa vira um único resultado, como veio.
pub fn hits(raw: &str) -> Vec<Hit> {
    let clean = |v: &Value| v.as_str().unwrap_or_default().replace("<mark>", "").replace("</mark>", "");
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        let snippet = raw.trim().to_owned();
        let whole = Hit { title: "Resposta do servidor".into(), snippet };
        return (!whole.snippet.is_empty()).then_some(whole).into_iter().collect();
    };
    let list = value["hits"].as_array().cloned().unwrap_or_default();
    list.iter()
        .map(|h| {
            let title = clean(&h["title"]);
            let title = if title.is_empty() { clean(&h["path"]) } else { title };
            Hit { title, snippet: without_heading(&clean(&h["snippet"])) }
        })
        .collect()
}

pub fn view(
    found: &[Hit],
    close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let ink = cx.ink();
    let rows = found.iter().map(|hit| {
        div()
            .p_3()
            .border_b_1()
            .border_color(ink.border)
            .child(div().font_weight(FontWeight::BOLD).text_color(ink.ink).child(hit.title.clone()))
            .child(div().line_clamp(4).text_sm().child(hit.snippet.clone()))
    });
    panel(cx)
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(ink.border)
                .child(section("Achado no servidor", cx))
                .child(icon_button("close-search", IconName::X, "Fechar a busca", cx).on_click(close)),
        )
        .child(if found.is_empty() {
            empty("Nada encontrado", "Tente outras palavras.", cx).m_3().into_any_element()
        } else {
            div().id("hits").flex_1().min_h_0().overflow_y_scroll().children(rows).into_any_element()
        })
        .into_any_element()
}
