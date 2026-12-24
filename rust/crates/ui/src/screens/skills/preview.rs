//! O que um sistema traz, antes de instalar: nome, por onde começa, as skills e a confiança nos scripts.

use gpui_kit::{
    component::{
        checkbox::Checkbox,
        input::{Input, InputState},
    },
    prelude::FluentBuilder,
    *,
};
use vesta_contract::systems::{InstallSystem, PreviewSkill, SystemPreview};

use super::systems::SystemsView;
use crate::{
    bridge::{ask, notify},
    format::{count, plural},
    kit::{button, button_off, confirm, field, hud, panel, picker, section, tag, warning},
    theme::{ActiveInk, MONO},
};

const ROW: f32 = 58.;

pub struct Preview {
    read: SystemPreview,
    name: Entity<InputState>,
    entry: String,
    trust: bool,
}

impl Preview {
    pub fn new(read: SystemPreview, window: &mut Window, cx: &mut Context<SystemsView>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(read.name.clone()));
        let entry = read.entry.clone();
        Self { read, name, entry, trust: false }
    }
}

fn row(skill: &PreviewSkill, entry: &str, cx: &App) -> Div {
    let ink = cx.ink();
    let mut facts = format!("{} tokens", count(skill.tokens));
    if skill.files > 0 {
        facts = format!("{facts} · {}", plural(skill.files, "arquivo", "arquivos"));
    }
    if skill.skipped > 0 {
        facts = format!("{facts} · {} de fora", skill.skipped);
    }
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
                    div()
                        .truncate()
                        .font_family(MONO)
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink.ink)
                        .child(format!("/{}", skill.name)),
                )
                .child(div().truncate().text_sm().text_color(ink.muted).child(skill.description.clone())),
        )
        .when(skill.name == entry, |d| d.child(tag("começa aqui", false, cx)))
        .when(skill.scripts, |d| d.child(tag("scripts", true, cx)))
        .child(hud(facts).flex_none().text_color(ink.faint))
}

impl SystemsView {
    fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preview) = &self.preview else { return };
        let read = &preview.read;
        let request = InstallSystem {
            scan: read.scan.clone(),
            name: preview.name.read(cx).value().to_string(),
            entry: preview.entry.clone(),
            trust: preview.trust.then(|| read.hash.clone()),
            replace: read.exists,
        };
        if !read.exists {
            return Self::send(request, cx);
        }
        let view = cx.entity();
        let detail = "A versão que está no VeSTA é substituída.";
        confirm("Atualizar o sistema?", detail, "Atualizar", window, cx, move |cx| {
            view.update(cx, |_, cx| Self::send(request, cx));
        });
    }

    fn send(request: InstallSystem, cx: &mut Context<Self>) {
        ask(request, cx, |this, system, cx| {
            this.preview = None;
            notify(format!("Sistema {} instalado.", system.name), cx);
            cx.notify();
        });
    }

    pub fn preview_view(&self, preview: &Preview, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let read = &preview.read;
        let view = cx.entity();
        let entries = read.skills.iter().map(|k| (k.name.clone(), format!("/{}", k.name).into())).collect();
        let entry = picker("preview-entry", entries, &preview.entry, cx, move |entry, _, cx| {
            view.update(cx, |this, cx| {
                if let Some(preview) = &mut this.preview {
                    preview.entry = entry;
                    cx.notify();
                }
            });
        });
        let commit = read.origin.commit.get(..7).map(|c| format!(" · commit {c}")).unwrap_or_default();
        let license = if read.origin.license.is_empty() {
            String::new()
        } else {
            format!(" · {}", read.origin.license)
        };
        let view = cx.entity();
        let trust = Checkbox::new("trust").checked(preview.trust).label("Confio nesta origem").on_click(
            move |on, _, cx| {
                let on = *on;
                view.update(cx, |this, cx| {
                    if let Some(preview) = &mut this.preview {
                        preview.trust = on;
                        cx.notify();
                    }
                });
            },
        );
        let label = if read.exists { "Atualizar sistema" } else { "Instalar sistema" };
        let install = if read.tools && !preview.trust {
            button_off(label, cx).into_any_element()
        } else {
            button("install-system", label, true, cx)
                .on_click(cx.listener(|this, _, window, cx| this.install(window, cx)))
                .into_any_element()
        };
        let list = uniform_list(
            "preview-skills",
            read.skills.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                let Some(preview) = &this.preview else { return Vec::new() };
                let shown = preview.read.skills[range].iter();
                shown.map(|k| row(k, &preview.entry, cx).into_any_element()).collect::<Vec<_>>()
            }),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(section(
                &format!("Antes de instalar · {}", plural(read.skills.len(), "skill", "skills")),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap_4()
                    .child(field(
                        "Nome",
                        div().w(px(260.)).child(Input::new(&preview.name).id("system-name")),
                        cx,
                    ))
                    .child(field("Começa por", entry, cx))
                    .child(
                        hud(format!("{}{commit}{license}", read.origin.label))
                            .flex_1()
                            .truncate()
                            .text_color(ink.faint),
                    ),
            )
            .child(panel(cx).flex_1().min_h_0().child(list.size_full()))
            .when(read.tools, |d| {
                d.child(warning(
                    "Este sistema traz scripts. O VeSTA não roda nenhum deles, mas a IA pode rodar quando o \
                     sistema estiver ativo num chat.",
                    cx,
                ))
                .child(trust)
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(button("cancel-preview", "Cancelar", false, cx).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.preview = None;
                            cx.notify();
                        },
                    )))
                    .child(install),
            )
    }
}
