//! Um membro dentro do formulário: nome, papel, IA, modelo, o que pode fazer e a alma.

use gpui_kit::{
    component::input::{Input, InputState, Textarea, TextareaState},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    ai::{Connection, Mode, Provider},
    teams::{HERE, MemberInput},
};

use super::form::TeamForm;
use crate::{
    kit::{button, field, hud, installed_ais, models_of, panel, picker, segmented, tag},
    theme::ActiveInk,
};

pub struct MemberFields {
    /// Identifica os controles enquanto o formulário existe, mesmo com membros saindo.
    pub key: usize,
    id: String,
    pub name: Entity<InputState>,
    role: Entity<InputState>,
    soul: Entity<TextareaState>,
    pub provider: Provider,
    model: String,
    mode: Mode,
    pub lead: bool,
    place: String,
    soul_open: bool,
}

impl MemberFields {
    pub fn new(key: usize, m: MemberInput, window: &mut Window, cx: &mut Context<TeamForm>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Nome").default_value(m.name));
        let role = cx
            .new(|cx| InputState::new(window, cx).placeholder("Papel: o que ele faz").default_value(m.role));
        let soul = cx.new(|cx| {
            let mut text = TextareaState::new(window, cx)
                .placeholder("Quem é, como trabalha, o que sabe e o que nunca faz (como um SOUL.md).");
            text.set_value(m.soul, window, cx);
            text
        });
        Self {
            key,
            id: m.id,
            name,
            role,
            soul,
            provider: m.provider,
            model: m.model,
            mode: m.mode,
            lead: m.lead,
            place: m.place,
            soul_open: false,
        }
    }

    pub fn input(&self, cx: &App) -> MemberInput {
        MemberInput {
            id: self.id.clone(),
            name: self.name.read(cx).value().to_string(),
            role: self.role.read(cx).value().to_string(),
            soul: self.soul.read(cx).value().to_string(),
            provider: self.provider,
            model: self.model.clone(),
            mode: self.mode,
            lead: self.lead,
            place: self.place.clone(),
        }
    }

    /// `places`: onde ele pode rodar, este PC primeiro.
    pub fn view(
        &self,
        connections: &[Connection],
        places: &[(String, SharedString)],
        removable: bool,
        cx: &Context<TeamForm>,
    ) -> Div {
        let ink = cx.ink();
        let key = self.key;
        let id = |what: &str| SharedString::from(format!("member-{what}-{key}"));
        let form = cx.entity();
        let change = move |cx: &mut App, change: &dyn Fn(&mut MemberFields)| {
            form.update(cx, |form, cx| {
                if let Some(member) = form.members.iter_mut().find(|m| m.key == key) {
                    change(member);
                }
                cx.notify();
            });
        };
        // A IA atual continua na lista mesmo que não esteja instalada aqui.
        let mut ais = installed_ais(connections);
        if ais.iter().all(|a| a.0 != self.provider) {
            let name = self.provider.name();
            // Antes de a busca das IAs responder não dá para dizer que falta alguma.
            let note = if connections.is_empty() { "" } else { " (não instalada)" };
            ais.push((self.provider, format!("{name}{note}").into()));
        }
        let on = change.clone();
        let ai = picker(id("ai"), ais, &self.provider, cx, move |ai, _, cx| {
            on(cx, &|m| (m.provider, m.model) = (ai, String::new()));
        });
        let on = change.clone();
        let models = models_of(connections, self.provider);
        let model = picker(id("model"), models, &self.model, cx, move |model, _, cx| {
            on(cx, &|m| m.model = model.clone());
        });
        let on = change.clone();
        let modes = [(Mode::Edit, "Edita"), (Mode::Read, "Só lê")];
        // O `segmented` pede um id fixo: cada membro tem o seu escopo.
        let mode = div().id(id("mode")).child(segmented(
            "member-mode",
            &modes,
            self.mode,
            cx,
            move |mode, _, cx| {
                on(cx, &|m| m.mode = mode);
            },
        ));
        let on = change.clone();
        let place = (places.len() > 1 || self.place != HERE).then(|| {
            let mut places = places.to_vec();
            if places.iter().all(|p| p.0 != self.place) {
                places.push((self.place.clone(), "Lugar removido".into()));
            }
            picker(id("place"), places, &self.place, cx, move |place, _, cx| {
                on(cx, &|m| m.place = place.clone());
            })
        });
        let form = cx.entity();
        let lead = if self.lead {
            tag("líder", true, cx).into_any_element()
        } else {
            button(id("lead"), "Tornar líder", false, cx)
                .on_click(move |_, _, cx| {
                    form.update(cx, |form, cx| {
                        form.members.iter_mut().for_each(|m| m.lead = m.key == key);
                        cx.notify();
                    });
                })
                .into_any_element()
        };
        let on = change.clone();
        let open = self.soul_open;
        let soul_label = if open { "Fechar a alma" } else { "Alma" };
        let soul = button(id("soul"), soul_label, false, cx)
            .on_click(move |_, _, cx| on(cx, &|m| m.soul_open = !open));
        let form = cx.entity();
        let remove = removable.then(|| {
            button(id("remove"), "Tirar", false, cx).on_click(move |_, _, cx| {
                form.update(cx, |form, cx| form.remove(key, cx));
            })
        });
        panel(cx)
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(180.)).child(Input::new(&self.name).id(id("name"))))
                    .child(div().flex_1().min_w_0().child(Input::new(&self.role).id(id("role")))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(ai)
                    .child(model)
                    .child(mode)
                    .children(place)
                    .child(div().flex_1())
                    .child(lead)
                    .child(soul)
                    .children(remove),
            )
            .when(open, |d| {
                d.child(field(
                    "Alma",
                    div()
                        .h(px(120.))
                        .child(Textarea::new(&self.soul).h_full().accessibility_id(id("soul-text"))),
                    cx,
                ))
                .child(hud("Vai em todo turno deste agent").text_color(ink.faint))
            })
    }
}
