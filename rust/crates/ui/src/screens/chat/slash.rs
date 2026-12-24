//! O menu "/" acima do campo: as skills do VeSTA que casam com o que vem depois da barra.

use gpui_kit::{
    component::input::{Enter, Escape, IndentInline, MoveDown, MoveUp},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::skills::{SkillMeta, Skills};

use super::composer::Composer;
use crate::{
    bridge::ask,
    format::count,
    kit::{hud, pressable},
    theme::{ActiveInk, MONO},
};

const MAX: usize = 8;

#[derive(Default)]
pub struct Slash {
    /// As skills ligadas; `None` até a primeira barra.
    skills: Option<Vec<SkillMeta>>,
    index: usize,
    /// O texto em que a pessoa fechou o menu: ele só volta quando ela escrever outra coisa.
    closed: Option<String>,
}

/// O que foi escrito depois da última barra, se ela ainda está sendo escrita.
fn query(text: &str) -> Option<&str> {
    let (before, name) = text.rsplit_once('/')?;
    let starts = before.chars().next_back().is_none_or(char::is_whitespace);
    let valid = name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    (starts && valid).then_some(name)
}

impl Slash {
    fn matches(&self, text: &str) -> Vec<&SkillMeta> {
        let (Some(skills), Some(query)) = (&self.skills, query(text)) else { return Vec::new() };
        if self.closed.as_deref() == Some(text) {
            return Vec::new();
        }
        let mut found: Vec<_> = skills.iter().filter(|s| s.name.contains(query)).collect();
        found.sort_by_key(|s| (!s.name.starts_with(query), std::cmp::Reverse(s.uses)));
        found.truncate(MAX);
        found
    }
}

impl Composer {
    /// O texto mudou: o menu recomeça da primeira opção.
    pub(super) fn update_slash(&mut self, cx: &mut Context<Self>) {
        self.slash.index = 0;
        if self.slash.skills.is_none() && query(&self.input.read(cx).value()).is_some() {
            self.slash.skills = Some(Vec::new());
            ask(Skills, cx, |this, overview, cx| {
                this.slash.skills = Some(overview.skills.into_iter().filter(|s| s.enabled).collect());
                cx.notify();
            });
        }
        cx.notify();
    }

    fn slash_move(&mut self, by: isize, cx: &mut Context<Self>) {
        let len = self.slash.matches(&self.input.read(cx).value()).len();
        if len > 0 {
            self.slash.index = (self.slash.index as isize + by).rem_euclid(len as isize) as usize;
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn slash_complete(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let text = self.input.read(cx).value();
        let Some(name) = self.slash.matches(&text).get(self.slash.index).map(|s| s.name.clone()) else {
            return false;
        };
        self.pick_skill(&name, window, cx);
        true
    }

    fn pick_skill(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value();
        let before = text.rsplit_once('/').map_or("", |(before, _)| before);
        let text = format!("{before}/{name} ");
        self.input.update(cx, |input, cx| {
            input.set_value(text, window, cx);
            input.focus(window, cx);
        });
        self.keep_draft(cx);
        cx.notify();
    }

    /// Com o menu aberto, as teclas dele valem antes das do campo.
    pub(super) fn slash_keys(&self, field: Div, cx: &mut Context<Self>) -> Div {
        field
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| this.slash_move(-1, cx)))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| this.slash_move(1, cx)))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                if this.slash_complete(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, enter: &Enter, window, cx| {
                // Uma mensagem que é só o nome completo de uma skill já pode ir.
                let text = this.input.read(cx).value();
                let ready = this.slash.matches(&text).iter().any(|s| text.as_ref() == format!("/{}", s.name));
                if !enter.shift && !ready && this.slash_complete(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                let text = this.input.read(cx).value();
                if !this.slash.matches(&text).is_empty() {
                    this.slash.closed = Some(text.to_string());
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
    }

    pub(super) fn slash_menu(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let ink = cx.ink();
        let text = self.input.read(cx).value();
        let found = self.slash.matches(&text);
        if found.is_empty() {
            return None;
        }
        let rows = found.into_iter().enumerate().map(|(at, skill)| {
            let (chosen, name) = (at == self.slash.index, skill.name.clone());
            pressable(SharedString::from(format!("slash-{name}")), name.clone())
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .py(px(6.))
                .when(chosen, |d| d.bg(ink.ink).text_color(ink.paper))
                .when(!chosen, |d| d.hover(|s| s.bg(ink.hover)))
                .child(div().flex_none().font_family(MONO).text_sm().child(format!("/{name}")))
                .child(div().flex_1().min_w_0().truncate().text_sm().child(skill.description.clone()))
                .child(hud(format!("~{} tk", count(skill.tokens))).flex_none())
                .on_click(cx.listener(move |this, _, window, cx| this.pick_skill(&name, window, cx)))
        });
        let foot = hud("↑ ↓ escolhe · Tab completa · Esc fecha").px_3().py_2().text_color(ink.faint);
        Some(div().mb_2().bg(ink.panel).border_1().border_color(ink.line).children(rows).child(foot))
    }
}

#[cfg(test)]
mod tests {
    use super::query;

    #[test]
    fn only_a_slash_being_written_opens_the_menu() {
        assert_eq!(query("/"), Some(""));
        assert_eq!(query("use /rev"), Some("rev"));
        for text in ["src/app", "/rev agora", "https://x", "nada"] {
            assert_eq!(query(text), None, "{text}");
        }
    }
}
