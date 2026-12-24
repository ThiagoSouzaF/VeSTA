//! Criar ou mudar uma equipe: o projeto, o objetivo, quem está nela e os limites.

use gpui_kit::{
    component::input::{Input, InputState, Textarea, TextareaState},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    ai::{Connection, Connections},
    places::Places,
    project::{Project, Projects},
    teams::*,
};

use super::member_form::MemberFields;
use crate::{
    bridge::{ask, notify, request},
    kit::{button, button_off, field, installed_ais, panel, picker, section},
    theme::ActiveInk,
};

pub struct Closed;
impl EventEmitter<Closed> for TeamForm {}

pub struct TeamForm {
    /// `None`: equipe nova.
    id: Option<String>,
    name: Entity<InputState>,
    goal: Entity<TextareaState>,
    context: Entity<TextareaState>,
    pub members: Vec<MemberFields>,
    /// A chave do próximo membro.
    next: usize,
    project: String,
    projects: Vec<Project>,
    connections: Vec<Connection>,
    places: Vec<(String, SharedString)>,
    pub(super) max_parallel: u32,
    pub(super) budget: u64,
    pub(super) max_turns: u32,
    pub(super) memory: bool,
    saving: bool,
}

impl TeamForm {
    pub fn new(team: Option<&Team>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = team.map(Team::input).unwrap_or_default();
        let name = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Ex.: Equipe do site").default_value(input.name)
        });
        let area = |hint: &'static str, value: String, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut text = TextareaState::new(window, cx).placeholder(hint);
                text.set_value(value, window, cx);
                text
            })
        };
        let goal = area("O que a equipe deve entregar, e como saber que terminou.", input.goal, window, cx);
        let context = area(
            "O que todos devem saber: stack, convenções, links, o que não mexer.",
            input.context,
            window,
            cx,
        );
        window.focus(&name.read(cx).focus_handle(cx), cx);
        ask(Projects, cx, |this: &mut Self, projects: Vec<Project>, cx| {
            if this.project.is_empty() {
                this.project = projects.first().map(|p| p.id.clone()).unwrap_or_default();
            }
            this.projects = projects;
            cx.notify();
        });
        ask(Connections::default(), cx, |this: &mut Self, connections, cx| {
            this.connections = connections;
            this.pick_installed();
            cx.notify();
        });
        ask(Places, cx, |this: &mut Self, places, cx| {
            this.places = places.into_iter().map(|p| (p.id, p.name.into())).collect();
            cx.notify();
        });
        let mut this = Self {
            id: team.map(|t| t.id.clone()),
            name,
            goal,
            context,
            members: Vec::new(),
            next: 0,
            project: input.project_id,
            projects: Vec::new(),
            connections: Vec::new(),
            places: Vec::new(),
            max_parallel: input.max_parallel,
            budget: input.budget,
            max_turns: input.max_turns,
            memory: input.memory,
            saving: false,
        };
        let members = match team {
            Some(_) => input.members,
            None => templates().swap_remove(0).members,
        };
        members.into_iter().for_each(|m| this.add(m, window, cx));
        this
    }

    fn add(&mut self, member: MemberInput, window: &mut Window, cx: &mut Context<Self>) {
        self.members.push(MemberFields::new(self.next, member, window, cx));
        self.next += 1;
        cx.notify();
    }

    fn add_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let taken = |n: &str| self.members.iter().any(|m| m.name.read(cx).value() == n);
        let name = (1..).map(|i| format!("Agent {i}")).find(|n| !taken(n)).unwrap_or_default();
        self.add(MemberInput { name, ..Default::default() }, window, cx);
        self.pick_installed();
    }

    /// Numa equipe nova, quem pede uma IA que não existe aqui passa para a primeira instalada.
    fn pick_installed(&mut self) {
        let ais = installed_ais(&self.connections);
        let Some(&(first, _)) = ais.first() else { return };
        if self.id.is_none() {
            for m in self.members.iter_mut().filter(|m| ais.iter().all(|a| a.0 != m.provider)) {
                m.provider = first;
            }
        }
    }

    pub fn remove(&mut self, key: usize, cx: &mut Context<Self>) {
        self.members.retain(|m| m.key != key);
        if !self.members.iter().any(|m| m.lead)
            && let Some(first) = self.members.first_mut()
        {
            first.lead = true;
        }
        cx.notify();
    }

    fn template(&mut self, members: Vec<MemberInput>, window: &mut Window, cx: &mut Context<Self>) {
        self.members.clear();
        members.into_iter().for_each(|m| self.add(m, window, cx));
        self.pick_installed();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let input = TeamInput {
            name: self.name.read(cx).value().to_string(),
            project_id: self.project.clone(),
            goal: self.goal.read(cx).value().to_string(),
            context: self.context.read(cx).value().to_string(),
            members: self.members.iter().map(|m| m.input(cx)).collect(),
            max_parallel: self.max_parallel,
            budget: self.budget,
            max_turns: self.max_turns,
            memory: self.memory,
        };
        self.saving = true;
        cx.notify();
        let reply = request(SaveTeam { id: self.id.clone(), input }, cx);
        cx.spawn(async move |this, cx| {
            let reply = reply.await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                match reply {
                    Ok(_) => cx.emit(Closed),
                    // O texto continua na tela para a pessoa corrigir.
                    Err(error) => notify(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn members(&self, cx: &Context<Self>) -> Div {
        let removable = self.members.len() > 2;
        let templates = self.id.is_none().then(|| {
            let buttons = templates().into_iter().map(|t| {
                let members = t.members;
                button(t.id, t.label, false, cx).on_click(
                    cx.listener(move |this, _, window, cx| this.template(members.clone(), window, cx)),
                )
            });
            div().flex().flex_wrap().gap_2().children(buttons)
        });
        let more = (self.members.len() < MAX_MEMBERS).then(|| {
            div().flex().child(
                button("add-member", "Mais um agent", false, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.add_new(window, cx))),
            )
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section("Quem está na equipe", cx))
            .child(
                div().text_sm().text_color(cx.ink().muted).child(
                    "O líder planeja e distribui: os fios da mesa ligam você a ele e ele a cada um. Quem edita ganha uma branch própria.",
                ),
            )
            .children(templates)
            .children(self.members.iter().map(|m| m.view(&self.connections, &self.places, removable, cx)))
            .children(more)
    }
}

impl Render for TeamForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let projects = self.projects.iter().map(|p| (p.id.clone(), p.name.clone().into())).collect();
        let project = picker("team-project", projects, &self.project, cx, move |project, _, cx| {
            this.update(cx, |this, cx| (this.project = project, cx.notify()).1);
        });
        let label = if self.id.is_some() { "Salvar" } else { "Criar equipe" };
        let save = if self.saving {
            button_off(label, cx).into_any_element()
        } else {
            button("save-team", label, true, cx)
                .on_click(cx.listener(|this, _, _, cx| this.save(cx)))
                .into_any_element()
        };
        panel(cx)
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .child(section(if self.id.is_some() { "Editar a equipe" } else { "Nova equipe" }, cx))
            .child(
                div()
                    .flex()
                    .gap_4()
                    .child(div().flex_1().min_w_0().child(field("Nome", Input::new(&self.name).id("team-name"), cx)))
                    .child(field("Projeto", project, cx)),
            )
            .child(field(
                "Objetivo",
                div().h(px(80.)).child(Textarea::new(&self.goal).h_full().accessibility_id("team-goal")),
                cx,
            ))
            .child(field(
                "Contexto da equipe (opcional)",
                div().h(px(64.)).child(Textarea::new(&self.context).h_full().accessibility_id("team-context")),
                cx,
            ))
            .child(self.members(cx))
            .child(self.limits(cx))
            .when(!self.connections.is_empty() && installed_ais(&self.connections).is_empty(), |d| {
                d.child(crate::kit::warning("Nenhuma IA instalada. Confira as Conexões.", cx))
            })
            .child(div().text_sm().text_color(cx.ink().muted).child(
                "A equipe só trabalha com o VeSTA aberto e pausa sozinha no teto de tokens ou de turnos. Nada é publicado.",
            ))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        button("cancel-team-form", "Cancelar", false, cx)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed))),
                    )
                    .child(save),
            )
    }
}
