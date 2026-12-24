//! Criar uma quest: o objetivo, onde vale e quem planeja as etapas.

use gpui_kit::{
    component::input::{Input, InputState, Textarea, TextareaState},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    ai::{Connection, Connections, Provider},
    project::{Project, Projects},
    quests::{CreateQuest, NewQuest},
};

use crate::{
    bridge::{ask, notify, request},
    kit::{button, button_off, field, installed_ais, models_of, panel, picker, section, segmented, warning},
    nav::{self, Route},
    theme::ActiveInk,
};

pub struct Cancelled;
impl EventEmitter<Cancelled> for NewForm {}

pub struct NewForm {
    title: Entity<InputState>,
    goal: Entity<TextareaState>,
    guidelines: Entity<TextareaState>,
    project: Option<String>,
    projects: Vec<Project>,
    connections: Vec<Connection>,
    planner: Provider,
    model: String,
    parallel: u32,
    auto_start: bool,
    saving: bool,
}

impl NewForm {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("Ex.: Página de contato com testes"));
        let goal = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder("O que precisa ficar pronto, em linguagem simples.")
        });
        let guidelines = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Regras para todas as IAs: estilo, o que não mexer, como testar.")
        });
        window.focus(&title.read(cx).focus_handle(cx), cx);
        ask(Projects, cx, |this: &mut Self, projects, cx| (this.projects = projects, cx.notify()).1);
        ask(Connections::default(), cx, |this: &mut Self, connections, cx| {
            if let Some((first, _)) = installed_ais(&connections).first() {
                this.planner = *first;
            }
            this.connections = connections;
            cx.notify();
        });
        Self {
            title,
            goal,
            guidelines,
            project: None,
            projects: Vec::new(),
            connections: Vec::new(),
            planner: Provider::default(),
            model: String::new(),
            parallel: 2,
            auto_start: false,
            saving: false,
        }
    }

    fn save(&mut self, plan: bool, cx: &mut Context<Self>) {
        let new = NewQuest {
            title: self.title.read(cx).value().trim().to_owned(),
            goal: self.goal.read(cx).value().trim().to_owned(),
            guidelines: self.guidelines.read(cx).value().to_string(),
            project_id: self.project.clone(),
            max_parallel: Some(self.parallel),
            steps: Vec::new(),
            planner: plan.then(|| (self.planner, self.model.clone())),
            auto_start: plan && self.auto_start,
        };
        if new.title.is_empty() || new.goal.is_empty() {
            return notify("Preencha o título e o objetivo.", cx);
        }
        self.saving = true;
        cx.notify();
        let reply = request(CreateQuest(new), cx);
        cx.spawn(async move |this, cx| {
            let reply = reply.await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                match reply {
                    Ok(quest) => nav::go(Route::Quests(Some(quest.id)), cx),
                    // O texto continua na tela para a pessoa tentar de novo.
                    Err(error) => notify(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choices(&self, cx: &Context<Self>) -> Div {
        let this = cx.entity();
        let places: Vec<(Option<String>, SharedString)> = std::iter::once((None, "Espaço pessoal".into()))
            .chain(self.projects.iter().map(|p| (Some(p.id.clone()), p.name.clone().into())))
            .collect();
        let places = picker("quest-project", places, &self.project, cx, move |project, _, cx| {
            this.update(cx, |this, cx| (this.project = project, cx.notify()).1);
        });
        let this = cx.entity();
        let numbers = [(1, "1"), (2, "2"), (3, "3"), (4, "4")];
        let parallel = segmented("quest-parallel", &numbers, self.parallel, cx, move |n, _, cx| {
            this.update(cx, |this, cx| (this.parallel = n, cx.notify()).1);
        });
        let this = cx.entity();
        let ais = installed_ais(&self.connections);
        let ai = picker("quest-planner", ais, &self.planner, cx, move |ai, _, cx| {
            this.update(cx, |this, cx| {
                (this.planner, this.model) = (ai, String::new());
                cx.notify();
            });
        });
        let this = cx.entity();
        let models = models_of(&self.connections, self.planner);
        let model = picker("quest-model", models, &self.model, cx, move |model, _, cx| {
            this.update(cx, |this, cx| (this.model = model, cx.notify()).1);
        });
        let this = cx.entity();
        let starts = [(false, "Revisar antes"), (true, "Começar sozinha")];
        let start = segmented("quest-start", &starts, self.auto_start, cx, move |auto, _, cx| {
            this.update(cx, |this, cx| (this.auto_start = auto, cx.notify()).1);
        });
        div()
            .flex()
            .flex_wrap()
            .gap_4()
            .child(field("Projeto", places, cx))
            .child(field("Etapas ao mesmo tempo", parallel, cx))
            .child(field("Quem planeja", div().flex().gap_2().child(ai).child(model), cx))
            .child(field("Com o plano pronto", start, cx))
    }
}

impl Render for NewForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let no_ai = installed_ais(&self.connections).is_empty();
        let plan = if self.saving || no_ai {
            button_off("Planejar com IA", cx).into_any_element()
        } else {
            button("plan-quest", "Planejar com IA", true, cx)
                .on_click(cx.listener(|this, _, _, cx| this.save(true, cx)))
                .into_any_element()
        };
        let manual = if self.saving {
            button_off("Montar à mão", cx).into_any_element()
        } else {
            button("manual-quest", "Montar à mão", false, cx)
                .on_click(cx.listener(|this, _, _, cx| this.save(false, cx)))
                .into_any_element()
        };
        panel(cx)
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .child(section("Nova quest", cx))
            .child(field("Título", Input::new(&self.title).id("quest-title"), cx))
            .child(field(
                "Objetivo",
                div().h(px(96.)).child(Textarea::new(&self.goal).h_full().accessibility_id("quest-goal")),
                cx,
            ))
            .child(field(
                "Diretrizes (opcional)",
                div()
                    .h(px(72.))
                    .child(Textarea::new(&self.guidelines).h_full().accessibility_id("quest-guidelines")),
                cx,
            ))
            .child(self.choices(cx))
            .when(no_ai, |d| d.child(warning("Nenhuma IA instalada. Confira as Conexões.", cx)))
            .child(div().text_sm().text_color(ink.muted).child(
                "A IA escolhida só planeja: propõe as etapas e nada muda no projeto até a quest começar.",
            ))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        button("cancel-quest-form", "Voltar", false, cx)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Cancelled))),
                    )
                    .child(manual)
                    .child(plan),
            )
    }
}
