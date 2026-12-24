//! O que havia antes de cada troca: ler e voltar.

use gpui_kit::*;
use vesta_contract::refine::*;

use super::RefineScreen;
use crate::{
    bridge::{ask, notify},
    format::moment,
    kit::{button, confirm, hud, panel, section},
    theme::{ActiveInk, MONO},
};

impl RefineScreen {
    fn read_version(&mut self, n: u64, cx: &mut Context<Self>) {
        if self.reading.take().is_some_and(|(open, _)| open == n) {
            return cx.notify();
        }
        let lessons: Vec<String> =
            self.versions.iter().filter(|v| v.n == n).flat_map(|v| v.lessons.clone()).collect();
        ask(ReadVersion { target: self.target.clone(), n }, cx, move |this: &mut Self, mut text, cx| {
            if !lessons.is_empty() {
                text = format!("{text}\n\nLições aprovadas:\n- {}", lessons.join("\n- "));
            }
            this.reading = Some((n, text));
            cx.notify();
        });
    }

    fn restore(&mut self, n: u64, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        let title = format!("Voltar à versão {n}?");
        let detail = "O texto em uso é trocado pelo dessa versão. O de agora também fica guardado.";
        confirm(&title, detail, "Trocar", window, cx, move |cx| {
            this.update(cx, |this, cx| {
                let restore = RestoreVersion { target: this.target.clone(), n };
                this.change(restore, cx, move |this, _, cx| {
                    this.reading = None;
                    notify(format!("Voltou à versão {n}. A que estava em uso ficou guardada."), cx);
                });
            });
        });
    }

    pub(super) fn versions_panel(&self, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let rows = self.versions.iter().map(|version| {
            let n = version.n;
            let open = self.reading.as_ref().filter(|(open, _)| *open == n);
            let read = if open.is_some() { "Fechar" } else { "Ler" };
            div()
                .flex()
                .flex_col()
                .gap_2()
                .py_2()
                .border_t_1()
                .border_color(ink.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .w(px(44.))
                                .flex_none()
                                .font_family(MONO)
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink.ink)
                                .child(format!("v{n}")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(div().w_full().child(version.note.clone()))
                                .child(hud(moment(version.at)).text_color(ink.faint)),
                        )
                        .child(
                            button(("read-version", n as usize), read, false, cx)
                                .on_click(cx.listener(move |this, _, _, cx| this.read_version(n, cx))),
                        )
                        .child(
                            button(("restore-version", n as usize), "Trocar por esta", false, cx).on_click(
                                cx.listener(move |this, _, window, cx| this.restore(n, window, cx)),
                            ),
                        ),
                )
                .children(open.map(|(_, text)| {
                    div()
                        .id("version-text")
                        .w_full()
                        .max_h(px(320.))
                        .overflow_y_scroll()
                        .p_3()
                        .bg(ink.bg)
                        .border_1()
                        .border_color(ink.border)
                        .font_family(MONO)
                        .text_size(rems(0.8))
                        .child(text.clone())
                }))
        });
        panel(cx)
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .child(section("Versões anteriores", cx))
            .child(div().children(rows.collect::<Vec<_>>()))
    }
}
