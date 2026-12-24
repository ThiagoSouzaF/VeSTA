//! Depois de ler a origem: quais skills trazer, e se uma IA adapta antes.

use std::pin::Pin;

use gpui_kit::{
    component::{checkbox::Checkbox, switch::Switch},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::skills::{AdaptSkills, KeepSkills, ScanCandidate};

use super::{Goto, add::AddView, bits};
use crate::{
    bridge::{notify, request},
    format::{count, plural},
    kit::{button, button_off, field, hud, installed_ais, models_of, panel, picker, section, tag},
    theme::{ActiveInk, MONO},
};

const ROW: f32 = 78.;

fn row(candidate: &ScanCandidate, picked: bool, cx: &Context<AddView>) -> impl IntoElement {
    let ink = cx.ink();
    let key = candidate.key;
    let this = cx.entity();
    let worst = candidate.health.iter().min_by_key(|f| f.level);
    let note = match worst.filter(|f| f.level != vesta_contract::skills::Level::Tip) {
        Some(found) => found.text.clone(),
        None => candidate.description.clone(),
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
            Checkbox::new(("pick", key))
                .checked(picked)
                .accessibility_label(format!("Trazer {}", candidate.name))
                .on_click(move |on, _, cx| {
                    let on = *on;
                    this.update(cx, |this, cx| {
                        if on {
                            this.picked.insert(key);
                        } else {
                            this.picked.remove(&key);
                        }
                        cx.notify();
                    });
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .font_family(MONO)
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink.ink)
                        .child(format!("/{}", candidate.name)),
                )
                .child(div().truncate().text_sm().text_color(ink.muted).child(note)),
        )
        .children(bits::health_tag(&candidate.health, cx))
        .when(candidate.exists, |d| d.child(tag("já no VeSTA", false, cx)))
        .when(candidate.has_scripts, |d| d.child(tag("tem scripts", true, cx)))
        .child(hud(format!("{} tokens", count(candidate.tokens))).flex_none().text_color(ink.faint))
}

impl AddView {
    /// Cria os rascunhos (como veio ou adaptados) e leva para a revisão.
    fn bring(&mut self, adapt: bool, cx: &mut Context<Self>) {
        let Some(scan) = &self.scan else { return };
        let (scan, keys) = (scan.id.clone(), self.picked.iter().copied().collect::<Vec<_>>());
        let request_lang = if self.adapter.keep_language { "keep" } else { "pt-BR" };
        let adapt = adapt.then(|| AdaptSkills {
            scan: scan.clone(),
            keys: keys.clone(),
            provider: self.adapter.provider,
            model: self.adapter.model.clone(),
            lang: request_lang.into(),
        });
        self.busy = true;
        cx.notify();
        let reply: Pin<Box<dyn Future<Output = anyhow::Result<Vec<String>>>>> = match adapt {
            Some(adapt) => Box::pin(request(adapt, cx)),
            None => Box::pin(request(KeepSkills { scan, keys }, cx)),
        };
        cx.spawn(async move |this, cx| {
            let reply = reply.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match reply {
                    Ok(_) => cx.emit(Goto::Drafts),
                    Err(error) => notify(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn adapter_row(&self, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let this = cx.entity();
        let ais = picker(
            "adapt-ai",
            installed_ais(&self.connections),
            &self.adapter.provider,
            cx,
            move |p, _, cx| {
                this.update(cx, |this, cx| {
                    (this.adapter.provider, this.adapter.model) = (p, String::new());
                    cx.notify();
                });
            },
        );
        let this = cx.entity();
        let models = models_of(&self.connections, self.adapter.provider);
        let models = picker("adapt-model", models, &self.adapter.model, cx, move |model, _, cx| {
            this.update(cx, |this, cx| (this.adapter.model = model, cx.notify()).1);
        });
        let this = cx.entity();
        let language = Switch::new("keep-language")
            .checked(self.adapter.keep_language)
            .accessibility_label("Manter o idioma original")
            .on_click(move |on, _, cx| {
                let on = *on;
                this.update(cx, |this, cx| (this.adapter.keep_language = on, cx.notify()).1);
            });
        div()
            .flex()
            .flex_wrap()
            .items_end()
            .gap_4()
            .text_color(ink.muted)
            .child(field("IA que adapta", ais, cx))
            .child(field("Modelo", models, cx))
            .child(field("Manter o idioma original", div().h(px(28.)).child(language), cx))
    }

    pub fn pick(&self, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let Some(scan) = &self.scan else { return div() };
        let title = format!(
            "{} em {}",
            plural(scan.candidates.len(), "skill", "skills"),
            if scan.label.is_empty() { "texto" } else { &scan.label }
        );
        let total = scan.candidates.len();
        let list = uniform_list(
            "candidates",
            total,
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                let Some(scan) = &this.scan else { return Vec::new() };
                let shown = scan.candidates[range].iter();
                shown.map(|c| row(c, this.picked.contains(&c.key), cx).into_any_element()).collect::<Vec<_>>()
            }),
        );
        let chosen = self.picked.len();
        let can = chosen > 0 && !self.busy;
        let ai = !installed_ais(&self.connections).is_empty();
        let keep = if can {
            button("keep", "Trazer como veio", true, cx)
                .on_click(cx.listener(|this, _, _, cx| this.bring(false, cx)))
                .into_any_element()
        } else {
            button_off("Trazer como veio", cx).into_any_element()
        };
        let adapt = if can && ai {
            button("adapt", "Adaptar com IA", false, cx)
                .on_click(cx.listener(|this, _, _, cx| this.bring(true, cx)))
                .into_any_element()
        } else {
            button_off("Adaptar com IA", cx).into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(section(&title, cx))
                    .when(scan.truncated, |d| d.child(tag("lista cortada", true, cx)))
                    .child(div().flex_1())
                    .child(button("back-sources", "Voltar", false, cx).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.scan = None;
                            cx.notify();
                        },
                    ))),
            )
            .child(panel(cx).flex_1().min_h_0().child(list.size_full()))
            .child(
                panel(cx)
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .justify_between()
                    .gap_3()
                    .p_3()
                    .child(if ai {
                        self.adapter_row(cx)
                    } else {
                        div().text_color(ink.muted).child("Nenhuma IA instalada para adaptar.")
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(hud(plural(chosen, "escolhida", "escolhidas")).text_color(ink.muted))
                            .child(adapt)
                            .child(keep),
                    ),
            )
            .child(div().text_sm().text_color(ink.muted).child(
                "Adaptar reescreve a skill para funcionar em todas as IAs e usa a sua assinatura. Nada entra sem a \
                 sua revisão.",
            ))
    }
}
