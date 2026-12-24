//! Escrever uma etapa nova ou mudar uma que ainda não rodou.

use gpui_kit::{
    component::input::{Input, InputState, Textarea, TextareaState},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    ai::{Connection, Mode, Provider},
    quests::*,
};

use super::order;
use crate::{
    bridge::{notify, request},
    kit::{
        button, button_off, field, hud, installed_ais, models_of, panel, picker, pressable, section,
        segmented,
    },
    paint,
    theme::ActiveInk,
};

pub struct Closed;
impl EventEmitter<Closed> for StepForm {}

pub struct StepForm {
    quest: String,
    /// `None`: etapa nova.
    step: Option<String>,
    title: Entity<InputState>,
    instructions: Entity<TextareaState>,
    connections: Vec<Connection>,
    provider: Provider,
    model: String,
    mode: Mode,
    kind: StepKind,
    depends_on: Vec<String>,
    /// As outras etapas, com o número que aparece na lista.
    others: Vec<(String, String)>,
    saving: bool,
}

impl StepForm {
    pub fn new(
        quest: &Quest,
        step: Option<&str>,
        connections: &[Connection],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ordered = order::by_dependency(&quest.steps);
        let others = ordered
            .iter()
            .enumerate()
            .filter(|(_, s)| Some(s.id.as_str()) != step)
            .map(|(i, s)| (s.id.clone(), format!("{}. {}", i + 1, s.title)))
            .collect();
        let old = step.and_then(|id| quest.step(id)).cloned();
        let new = || Step {
            provider: installed_ais(connections).first().map(|a| a.0).unwrap_or_default(),
            // A nova vem depois da última, que é o caso comum.
            depends_on: ordered.last().map(|s| s.id.clone()).into_iter().collect(),
            ..Default::default()
        };
        let old = old.unwrap_or_else(new);
        let title = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Título da etapa").default_value(old.title.clone())
        });
        let instructions = cx.new(|cx| {
            let mut text = TextareaState::new(window, cx).placeholder(
                "O que esta IA deve fazer. Os resultados das etapas anteriores chegam sozinhos.",
            );
            text.set_value(old.instructions.clone(), window, cx);
            text
        });
        window.focus(&title.read(cx).focus_handle(cx), cx);
        Self {
            quest: quest.id.clone(),
            step: step.map(str::to_owned),
            title,
            instructions,
            connections: connections.to_vec(),
            provider: old.provider,
            model: old.model,
            mode: old.mode,
            kind: old.kind,
            depends_on: old.depends_on,
            others,
            saving: false,
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let title = self.title.read(cx).value().trim().to_owned();
        let instructions = self.instructions.read(cx).value().trim().to_owned();
        if title.is_empty() || instructions.is_empty() {
            return notify("Preencha o título e as instruções da etapa.", cx);
        }
        let spec = StepSpec {
            id: None,
            title: Some(title),
            instructions: Some(instructions),
            provider: Some(self.provider),
            model: Some(self.model.clone()),
            mode: Some(self.mode),
            depends_on: Some(self.depends_on.clone()),
            kind: Some(self.kind),
        };
        self.saving = true;
        cx.notify();
        let (id, by) = (self.quest.clone(), String::new());
        match self.step.clone() {
            Some(step) => self.send(UpdateStep { id, step, change: spec, by }, cx),
            None => self.send(AddStep { id, spec, by }, cx),
        }
    }

    fn send<R: vesta_contract::Request>(&self, change: R, cx: &mut Context<Self>) {
        let reply = request(change, cx);
        cx.spawn(async move |this, cx| {
            let reply = reply.await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                match reply {
                    Ok(_) => cx.emit(Closed),
                    Err(error) => notify(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choices(&self, cx: &Context<Self>) -> Div {
        let this = cx.entity();
        // A IA atual continua na lista mesmo que tenha sido desinstalada.
        let mut ais = installed_ais(&self.connections);
        if ais.iter().all(|a| a.0 != self.provider) {
            ais.push((self.provider, self.provider.name().into()));
        }
        let ai = picker("step-ai", ais, &self.provider, cx, move |ai, _, cx| {
            this.update(cx, |this, cx| {
                (this.provider, this.model) = (ai, String::new());
                if ai == Provider::Drael && this.mode == Mode::Ask {
                    this.mode = Mode::Read;
                }
                cx.notify();
            });
        });
        let this = cx.entity();
        let mut models = models_of(&self.connections, self.provider);
        if models.iter().all(|m| m.0 != self.model) {
            models.push((self.model.clone(), self.model.clone().into()));
        }
        let model = picker("step-model", models, &self.model, cx, move |model, _, cx| {
            this.update(cx, |this, cx| (this.model = model, cx.notify()).1);
        });
        let this = cx.entity();
        let modes: Vec<(Mode, &'static str)> = Mode::ALL
            .into_iter()
            .filter(|m| !(self.provider == Provider::Drael && *m == Mode::Ask))
            .map(|m| (m, m.name()))
            .collect();
        let mode = segmented("step-mode", &modes, self.mode, cx, move |mode, _, cx| {
            this.update(cx, |this, cx| (this.mode = mode, cx.notify()).1);
        });
        let this = cx.entity();
        let kinds = [(StepKind::Work, "Trabalho"), (StepKind::Review, "Revisão")];
        let kind = segmented("step-kind", &kinds, self.kind, cx, move |kind, _, cx| {
            this.update(cx, |this, cx| (this.kind = kind, cx.notify()).1);
        });
        let model = (self.provider != Provider::Drael).then(|| field("Modelo", model, cx));
        div()
            .flex()
            .flex_wrap()
            .gap_4()
            .child(field("IA", ai, cx))
            .children(model)
            .child(field("Acesso", mode, cx))
            // O tipo de uma etapa que já existe não muda.
            .when(self.step.is_none(), |d| d.child(field("Tipo", kind, cx)))
    }

    fn dependencies(&self, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let chips = self.others.iter().enumerate().map(|(i, (id, label))| {
            let on = self.depends_on.contains(id);
            let id = id.clone();
            pressable(("dep", i), label.clone())
                .relative()
                .px_2()
                .py_1()
                .text_sm()
                .border_1()
                .border_color(if on { ink.ink.opacity(0.) } else { ink.line })
                .text_color(if on { ink.paper } else { ink.muted })
                .when(on, |d| d.child(paint::cut(ink.ink, None)))
                .child(div().relative().child(label.clone()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    match this.depends_on.iter().position(|d| *d == id) {
                        Some(at) => drop(this.depends_on.remove(at)),
                        None => this.depends_on.push(id.clone()),
                    }
                    cx.notify();
                }))
        });
        let chips: Vec<_> = chips.collect();
        let free = self
            .depends_on
            .is_empty()
            .then(|| hud("Nenhuma: começa já, junto com as outras").text_color(ink.faint));
        field(
            "Só começa depois de",
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().flex().flex_wrap().gap_2().children(chips))
                .children(free),
            cx,
        )
    }
}

impl Render for StepForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let heading = if self.step.is_some() { "Mudar etapa" } else { "Nova etapa" };
        let save = if self.saving {
            button_off("Salvando…", cx).into_any_element()
        } else {
            button("save-step", "Salvar etapa", true, cx)
                .on_click(cx.listener(|this, _, _, cx| this.save(cx)))
                .into_any_element()
        };
        panel(cx)
            .border_color(ink.ink)
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(section(heading, cx))
            .child(field("Título", Input::new(&self.title).id("step-title"), cx))
            .child(field(
                "Instruções",
                div()
                    .h(px(96.))
                    .child(Textarea::new(&self.instructions).h_full().accessibility_id("step-text")),
                cx,
            ))
            .child(self.choices(cx))
            .when(!self.others.is_empty(), |d| d.child(self.dependencies(cx)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        button("cancel-step", "Descartar", false, cx)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed))),
                    )
                    .child(save),
            )
    }
}
