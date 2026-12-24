//! Peças que as abas de skills repetem.

use gpui_kit::{assets::IconName, *};
use vesta_contract::{
    ai::Provider,
    skills::{Finding, Level, SkillMode},
};

use crate::{
    format::plural,
    kit::{hud, icon, segmented, tag},
    theme::{ActiveInk, MONO},
};

/// A marca do pior achado; nada quando são só dicas.
pub fn health_tag(found: &[Finding], cx: &App) -> Option<Div> {
    let of = |level| found.iter().filter(|f| f.level == level).count();
    match (of(Level::Risk), of(Level::Warn)) {
        (0, 0) => None,
        (0, warns) => Some(tag(plural(warns, "aviso", "avisos"), false, cx)),
        (risks, _) => Some(tag(plural(risks, "risco", "riscos"), true, cx)),
    }
}

pub fn health_list(found: &[Finding], cx: &App) -> Div {
    let ink = cx.ink();
    let rows = found.iter().map(|f| {
        let (mark, label) = match f.level {
            Level::Risk => (IconName::ShieldAlert, "Risco"),
            Level::Warn => (IconName::TriangleAlert, "Aviso"),
            Level::Tip => (IconName::Check, "Dica"),
        };
        let place = f.file.as_deref().filter(|p| *p != "SKILL.md").map(|p| format!(" ({p})"));
        div()
            .flex()
            .gap_2()
            .text_sm()
            .child(icon(mark).text_color(ink.ink))
            .child(hud(label).w(px(48.)).flex_none().text_color(ink.ink).font_weight(FontWeight::BOLD))
            .child(div().flex_1().min_w_0().child(format!("{}{}", f.text, place.unwrap_or_default())))
    });
    div().flex().flex_col().gap_1().children(rows)
}

/// Em quais IAs a skill não funciona, e por quê.
pub fn broken(compat: &std::collections::BTreeMap<String, String>) -> Vec<String> {
    let name =
        |id: &str| Provider::ALL.iter().find(|p| p.id() == id).map_or(id.to_owned(), |p| p.name().into());
    compat.iter().filter(|(_, why)| *why != "ok").map(|(id, why)| format!("{}: {why}", name(id))).collect()
}

pub fn mode_picker(
    id: &'static str,
    mode: SkillMode,
    cx: &App,
    on: impl Fn(SkillMode, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let modes = [(SkillMode::Auto, "A IA decide"), (SkillMode::Slash, "Só com /")];
    div().flex().child(segmented(id, &modes, mode, cx, on))
}

/// Um texto cru (SKILL.md, arquivo de apoio) num quadro que rola.
pub fn source(id: impl Into<ElementId>, text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let ink = cx.ink();
    div()
        .id(id.into())
        .size_full()
        .overflow_y_scroll()
        .p_3()
        .bg(ink.bg)
        .border_1()
        .border_color(ink.border)
        .font_family(MONO)
        .text_size(rems(0.8))
        .child(text.into())
}
