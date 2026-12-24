//! Os blocos do formulário: quem faz, as skills, como trabalha e o rodapé.

use gpui_kit::{
    TestSupportExt,
    component::{
        input::{Input, Textarea},
        switch::Switch,
    },
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    agents::{AgentInput, MAX_ATTEMPTS},
    ai::{Mode, Provider},
};

use super::form::AgentForm;
use crate::{
    kit::{button, button_off, field, installed_ais, models_of, panel, picker, section},
    paint,
    theme::ActiveInk,
};

const MAX_OWN_SKILLS: usize = 8;

/// Uma caixa de marcar em forma de selo: invertida quando escolhida.
pub(super) fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    cx: &App,
) -> base::ObservedElement<Stateful<Div>> {
    let ink = cx.ink();
    let label = label.into();
    div()
        .id(id)
        .role(Role::CheckBox)
        .aria_label(label.clone())
        .test_support()
        .relative()
        .px_2()
        .py_1()
        .cursor_pointer()
        .border_1()
        .border_color(ink.line)
        .text_color(if on { ink.paper } else { ink.muted })
        .when(on, |d| d.child(paint::cut(ink.ink, None)))
        .child(div().relative().child(label))
}

pub(super) fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    div().text_sm().text_color(cx.ink().muted).child(text.into())
}

impl AgentForm {
    fn who(&self, cx: &Context<Self>) -> Div {
        let input = &self.input;
        let mut ais = installed_ais(&self.connections);
        // Enquanto a busca não respondeu, não dá para dizer que falta.
        if !self.connections.is_empty() && !ais.iter().any(|a| a.0 == input.provider) {
            ais.push((input.provider, format!("{} (não instalada)", input.provider.name()).into()));
        } else if self.connections.is_empty() {
            ais.push((input.provider, input.provider.name().into()));
        }
        let this = cx.entity();
        let ais = picker("agent-ai", ais, &input.provider, cx, move |provider, _, cx| {
            this.update(cx, |this, cx| this.change(cx, |f| f.set_provider(provider)));
        });
        let this = cx.entity();
        let models = models_of(&self.connections, input.provider);
        let models = picker("agent-model", models, &input.model, cx, move |model, _, cx| {
            this.update(cx, |this, cx| this.change(cx, |f| f.input.model = model));
        });
        let projects: Vec<(Option<String>, SharedString)> = std::iter::once((None, "Espaço pessoal".into()))
            .chain(self.projects.iter().map(|p| (Some(p.id.clone()), p.name.clone().into())))
            .collect();
        let this = cx.entity();
        let projects = picker("agent-project", projects, &input.project_id, cx, move |project, _, cx| {
            this.update(cx, |this, cx| this.change(cx, |f| f.input.project_id = project));
        });
        let modes = Mode::ALL
            .into_iter()
            .filter(|m| *m != Mode::Ask || input.provider != Provider::Drael)
            .map(|m| (m, m.name().into()))
            .collect();
        let this = cx.entity();
        let modes = picker("agent-mode", modes, &input.mode, cx, move |mode, _, cx| {
            this.update(cx, |this, cx| this.change(cx, |f| f.input.mode = mode));
        });
        let can = match input.mode {
            Mode::Read => "Só lê e responde.",
            Mode::Ask => "Cada comando ou edição espera você aprovar.",
            Mode::Edit => "Edita arquivos e roda comandos sem perguntar.",
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section("Quem faz", cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(field("IA", ais, cx))
                    .child(field("Modelo", models, cx))
                    .child(field("Projeto", projects, cx))
                    .child(field("Pode", modes, cx)),
            )
            .child(hint(format!("{can} Nunca publica nada fora do computador sem você."), cx))
    }

    pub(super) fn option(
        &self,
        id: &'static str,
        title: &'static str,
        text: impl Into<SharedString>,
        on: bool,
        set: fn(&mut AgentInput, bool),
        cx: &Context<Self>,
    ) -> Div {
        let this = cx.entity();
        let switch = Switch::new(id).checked(on).on_click(move |on, _, cx| {
            let on = *on;
            this.update(cx, |this, cx| this.change(cx, |f| set(&mut f.input, on)));
        });
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_color(cx.ink().ink).child(title))
                    .child(hint(text, cx)),
            )
            .child(switch)
    }

    fn own_skills(&self, cx: &Context<Self>) -> Div {
        let chosen = &self.input.skill_names;
        let library = self.skills.iter().map(|s| s.name.clone());
        // Uma escolhida que saiu da biblioteca continua à mostra, para poder ser tirada.
        let gone = chosen.iter().filter(|n| !self.skills.iter().any(|s| s.name == **n)).cloned();
        let chips = library.chain(gone).enumerate().map(|(i, name)| {
            let on = chosen.contains(&name);
            chip(("agent-skill", i), format!("/{name}"), on, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    let name = name.clone();
                    this.change(cx, |f| {
                        let chosen = &mut f.input.skill_names;
                        if on {
                            chosen.retain(|n| *n != name);
                        } else if chosen.len() < MAX_OWN_SKILLS {
                            chosen.push(name);
                        }
                    })
                },
            ))
        });
        let chips: Vec<_> = chips.collect();
        div().flex().flex_col().gap_2().child(section("Skills deste agent", cx)).child(if chips.is_empty() {
            hint("Nenhuma skill ligada na biblioteca (tela Skills).", cx)
        } else {
            div().flex().flex_wrap().gap_1().children(chips)
        })
    }

    fn options(&self, cx: &Context<Self>) -> Div {
        let input = &self.input;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(section("Como trabalha", cx))
            .child(self.option(
                "agent-check",
                "Conferência por outra IA",
                format!("Com critérios, outra IA confere o ok. São até {MAX_ATTEMPTS} tentativas."),
                input.check,
                |input, on| input.check = on,
                cx,
            ))
            .child(self.option(
                "agent-memory",
                "Memória",
                "Recebe e grava na memória do projeto, como um chat.",
                input.memory,
                |input, on| input.memory = on,
                cx,
            ))
            .child(self.option(
                "agent-skills",
                "Outras skills",
                "Pode carregar as skills ligadas do VeSTA quando combinarem.",
                input.skills,
                |input, on| input.skills = on,
                cx,
            ))
    }
}

impl Render for AgentForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let new = self.id.is_none();
        let save = if new { "Criar agent" } else { "Salvar" };
        let save = if self.saving {
            button_off("Salvando…", cx).into_any_element()
        } else {
            button("save-agent", save, true, cx)
                .on_click(cx.listener(|this, _, _, cx| this.save(cx)))
                .into_any_element()
        };
        let area = |state, id: &'static str, height: f32| {
            div().h(px(height)).child(Textarea::new(state).h_full().accessibility_id(id))
        };
        let body = div()
            .flex()
            .flex_col()
            .gap_5()
            .child(field("Nome", Input::new(&self.name).id("agent-name"), cx))
            .child(field("O que fazer", area(&self.prompt, "agent-prompt", 120.), cx))
            .child(field("Pronto quando (um por linha)", area(&self.criteria, "agent-criteria", 76.), cx))
            .child(self.who(cx))
            .child(self.when(cx))
            .child(self.own_skills(cx))
            .child(self.options(cx));
        panel(cx)
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(ink.border)
                    .child(section(if new { "Novo agent" } else { "Editar agent" }, cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(div().id("agent-form").size_full().overflow_y_scroll().p_4().child(body)),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .p_3()
                    .border_t_1()
                    .border_color(ink.border)
                    .child(
                        button("cancel-agent", "Cancelar", false, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                    )
                    .child(save),
            )
    }
}
