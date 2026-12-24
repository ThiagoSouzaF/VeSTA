//! Como um sistema aparece: o instalado, num cartão, e o achado nas IAs, numa linha.

use gpui_kit::{component::switch::Switch, prelude::FluentBuilder, *};
use vesta_contract::systems::{DeleteSystem, FoundSystem, SystemInput, SystemMeta, UpdateSystem};

use super::systems::SystemsView;
use crate::{
    bridge::tell,
    format::plural,
    kit::{button, button_off, confirm, hud, panel, picker, tag},
    theme::{ActiveInk, MONO},
};

impl SystemsView {
    pub fn card(&self, system: &SystemMeta, index: usize, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let open = self.open.as_deref() == Some(&system.id);
        let id = system.id.clone();
        let toggle = system.id.clone();
        let remove = (system.id.clone(), system.name.clone());
        let origin = &system.origin;
        let from = if origin.kind == "vesta" { "Vem com o VeSTA".to_owned() } else { origin.label.clone() };
        let commit = origin.commit.get(..7).map(|c| format!(" @{c}")).unwrap_or_default();
        let url = (origin.kind == "github" && !origin.url.is_empty()).then(|| origin.url.clone());
        let entry = system.entry.clone();
        let entries = system.skills.iter().map(|k| (k.name.clone(), format!("/{}", k.name).into())).collect();
        let change = system.id.clone();
        let entry = picker(("system-entry", index), entries, &entry, cx, move |entry, _, cx| {
            tell(UpdateSystem { id: change.clone(), entry: Some(entry), ..Default::default() }, cx)
        });
        panel(cx)
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(if system.enabled { ink.ink } else { ink.faint })
                                    .child(system.name.clone()),
                            )
                            .child(hud(format!("{from}{commit}")).truncate().text_color(ink.faint)),
                    )
                    .when(system.tools, |d| d.child(tag("traz scripts", true, cx)))
                    .child(tag(plural(system.skills.len(), "skill", "skills"), false, cx))
                    .child(
                        Switch::new(("system-on", index))
                            .checked(system.enabled)
                            .accessibility_label(format!("Ligar {}", system.name))
                            .on_click(move |on, _, cx| {
                                let change = UpdateSystem {
                                    id: toggle.clone(),
                                    enabled: Some(*on),
                                    ..Default::default()
                                };
                                tell(change, cx)
                            }),
                    ),
            )
            .child(div().line_clamp(2).text_sm().child(system.description.clone()))
            .when(open, |d| {
                d.child(div().border_t_1().border_color(ink.border).pt_2().children(
                    system.skills.iter().map(|k| {
                        div()
                            .flex()
                            .gap_3()
                            .text_sm()
                            .child(
                                div()
                                    .w(px(200.))
                                    .flex_none()
                                    .truncate()
                                    .font_family(MONO)
                                    .child(format!("/{}", k.name)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(ink.muted)
                                    .child(k.description.clone()),
                            )
                    }),
                ))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(hud("Começa por").text_color(ink.muted))
                    .child(entry)
                    .child(div().flex_1())
                    .child(
                        button(
                            ("system-skills", index),
                            if open { "Esconder skills" } else { "Ver skills" },
                            false,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open = (!open).then(|| id.clone());
                            cx.notify();
                        })),
                    )
                    .children(url.map(|url| {
                        button(("system-update", index), "Atualizar", false, cx).on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.read(SystemInput::Github(url.clone()), window, cx)
                            },
                        ))
                    }))
                    .child(button(("system-remove", index), "Remover", false, cx).on_click(
                        move |_, window, cx| {
                            let (id, name) = remove.clone();
                            confirm(
                                &format!("Remover o sistema {name}?"),
                                "Ele sai do VeSTA com as skills e programas dele. Não dá para desfazer.",
                                "Remover",
                                window,
                                cx,
                                move |cx| tell(DeleteSystem(id), cx),
                            );
                        },
                    )),
            )
    }

    pub fn found_row(&self, group: &FoundSystem, index: usize, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let installed = self
            .systems
            .iter()
            .flatten()
            .any(|s| group.skills.iter().all(|k| s.skills.iter().any(|x| x.name == k.name)));
        let names: Vec<String> = group.skills.iter().map(|k| format!("/{}", k.name)).collect();
        let ais: Vec<&str> = group.providers.iter().map(|p| p.name()).collect();
        let key = group.key.clone();
        let action = if installed {
            button_off("Já no VeSTA", cx).into_any_element()
        } else {
            button(("found-system", index), format!("Ler {}", group.name), false, cx)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.read(SystemInput::Found(key.clone()), window, cx)
                }))
                .into_any_element()
        };
        div()
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(ink.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::BOLD).text_color(ink.ink).child(group.name.clone()))
                    .child(div().truncate().text_sm().text_color(ink.muted).child(names.join(", ")))
                    .child(
                        hud(format!("{} · {}", ais.join(" e "), group.label))
                            .truncate()
                            .text_color(ink.faint),
                    ),
            )
            .child(action)
    }
}
