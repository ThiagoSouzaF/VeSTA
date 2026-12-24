//! As skills que o Claude, o Codex e os outros já têm neste computador. O VeSTA só lê.

use gpui_kit::{assets::IconName, component::input::Input, *};
use vesta_contract::skills::{NativeSkill, ScanInput};

use super::add::AddView;
use crate::{
    kit::{button, button_off, empty, hud, icon, panel, tag},
    theme::{ActiveInk, MONO},
};

const ROW: f32 = 78.;

fn row(skill: &NativeSkill, index: usize, cx: &Context<AddView>) -> impl IntoElement {
    let ink = cx.ink();
    let dir = skill.dir.clone();
    let action = if skill.in_vesta {
        button_off("Já no VeSTA", cx).into_any_element()
    } else {
        button(("bring", index), format!("Trazer {}", skill.name), false, cx)
            .on_click(cx.listener(move |this, _, _, cx| this.read(ScanInput::Native(dir.clone()), cx)))
            .into_any_element()
    };
    div()
        .flex()
        .items_center()
        .gap_3()
        .h(px(ROW))
        .w_full()
        .px_4()
        .border_b_1()
        .border_color(ink.border)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div().flex().items_center().gap_2().child(tag(skill.provider.name(), false, cx)).child(
                        div()
                            .truncate()
                            .font_family(MONO)
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink.ink)
                            .child(skill.name.clone()),
                    ),
                )
                .child(div().truncate().text_sm().text_color(ink.muted).child(skill.description.clone()))
                .child(hud(&skill.label).truncate().text_color(ink.faint)),
        )
        .child(action)
}

impl AddView {
    pub fn native_list(&self, cx: &Context<Self>) -> AnyElement {
        let Some(native) = &self.native else { return hud("Procurando nas suas IAs…").into_any_element() };
        if native.is_empty() {
            return empty(
                "Nenhuma skill nas suas IAs",
                "O Claude e o Codex não têm skills neste computador.",
                cx,
            )
            .into_any_element();
        }
        let needle = self.search.read(cx).value().trim().to_lowercase();
        let visible: Vec<usize> = native
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                s.name.to_lowercase().contains(&needle) || s.description.to_lowercase().contains(&needle)
            })
            .map(|(i, _)| i)
            .collect();
        let list = uniform_list(
            "native",
            visible.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let native = this.native.as_deref().unwrap_or_default();
                let shown = visible[range].iter().filter_map(|&i| Some((native.get(i)?, i)));
                shown.map(|(s, i)| row(s, i, cx).into_any_element()).collect::<Vec<_>>()
            }),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().w(px(280.)).child(Input::new(&self.search).prefix(icon(IconName::Search))))
            .child(panel(cx).flex_1().min_h_0().child(list.size_full()))
            .into_any_element()
    }
}
