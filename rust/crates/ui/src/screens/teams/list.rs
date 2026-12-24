//! A lista das equipes, com o que cada uma espera da pessoa.

use gpui_kit::{prelude::FluentBuilder, *};
use vesta_contract::{
    Event,
    event::Domain,
    project::{Project, Projects},
    teams::{Team, Teams},
};

use super::{asks, form, words};
use crate::{
    bridge::{ask, listen},
    format::plural,
    kit::{button, button_off, empty, heading, hud, page, panel, pressable, section, tag},
    nav::{self, Route},
    theme::ActiveInk,
};

pub struct TeamList {
    /// `None` enquanto não chegam: não dá para dizer que não há nenhuma.
    teams: Option<Vec<Team>>,
    projects: Vec<Project>,
    asks: asks::Boxes,
    /// O formulário de equipe nova, no lugar da lista.
    form: Option<(Entity<form::TeamForm>, Subscription)>,
}

impl TeamList {
    pub fn new(cx: &mut Context<Self>) -> Self {
        listen(cx, |this: &mut Self, event, cx| match event {
            Event::Changed(Domain::Teams) => this.load(cx),
            Event::Changed(Domain::Projects) => this.load_projects(cx),
            _ => {}
        });
        let mut this = Self { teams: None, projects: Vec::new(), asks: Default::default(), form: None };
        this.load(cx);
        this.load_projects(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        ask(Teams, cx, |this: &mut Self, teams, cx| {
            this.teams = Some(teams);
            cx.notify();
        });
    }

    fn load_projects(&mut self, cx: &mut Context<Self>) {
        ask(Projects, cx, |this: &mut Self, projects, cx| (this.projects = projects, cx.notify()).1);
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| form::TeamForm::new(None, window, cx));
        let watch = cx.subscribe(&form, |this: &mut Self, _, _: &form::Closed, cx| {
            this.form = None;
            cx.notify();
        });
        self.form = Some((form, watch));
        cx.notify();
    }

    fn tile(&self, team: &Team, cx: &App) -> impl IntoElement {
        let ink = cx.ink();
        let place = self.projects.iter().find(|p| p.id == team.project_id);
        let working = team.members.iter().filter(|m| m.busy).count();
        let waiting = team.open_asks().count();
        let members =
            team.members.iter().map(|m| tag(format!("{} · {}", m.name, m.provider.name()), m.busy, cx));
        let id = team.id.clone();
        pressable(SharedString::from(format!("team-{id}")), team.name.clone())
            .relative()
            .bg(ink.panel)
            .border_1()
            .border_color(ink.border)
            .hover(|s| s.border_color(ink.ink))
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(words::status_tag(team, cx))
                    .when(working > 0, |d| d.child(hud(format!("{working} trabalhando"))))
                    .when(waiting > 0, |d| d.child(tag(format!("{waiting} esperando você"), true, cx)))
                    .child(div().flex_1())
                    .child(hud(place.map_or("Projeto removido", |p| p.name.as_str())).text_color(ink.faint)),
            )
            .child(div().font_weight(FontWeight::BOLD).text_color(ink.ink).child(team.name.clone()))
            .child(
                div()
                    .w_full()
                    .max_h(px(42.))
                    .overflow_hidden()
                    .text_color(ink.muted)
                    .child(team.goal.clone()),
            )
            .child(div().flex().flex_wrap().gap_1().children(members))
            .on_click(move |_, _, cx| nav::go(Route::Teams(Some(id.clone())), cx))
    }
}

impl Render for TeamList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((form, _)) = &self.form {
            return page("team-new", form.clone()).into_any_element();
        }
        let teams = self.teams.as_deref().unwrap_or_default();
        asks::sync(&mut self.asks, &teams.iter().collect::<Vec<_>>(), true, window, cx);
        let waiting = asks::ordered(&self.asks, cx);
        let new = if self.projects.is_empty() {
            button_off("Nova equipe", cx).into_any_element()
        } else {
            button("new-team", "Nova equipe", true, cx)
                .on_click(cx.listener(|this, _, window, cx| this.create(window, cx)))
                .into_any_element()
        };
        let body = match &self.teams {
            None => panel(cx).p_6().child("Carregando…").into_any_element(),
            Some(_) if self.projects.is_empty() => empty(
                "Nenhum projeto ainda.",
                "Adicione um projeto no Início para montar uma equipe nele.",
                cx,
            )
            .into_any_element(),
            Some(teams) if teams.is_empty() => empty(
                "Nenhuma equipe ainda.",
                "Comece em \"Nova equipe\": de um modelo, você revisa quem faz o quê antes de criar.",
                cx,
            )
            .into_any_element(),
            Some(teams) => div()
                .flex()
                .flex_col()
                .gap_3()
                .children(teams.iter().map(|t| self.tile(t, cx)))
                .into_any_element(),
        };
        let content = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                heading(
                    11,
                    "Equipes",
                    "Uma equipe de agents num projeto.",
                    "Cada agent tem um papel e uma IA. O líder distribui o objetivo em tarefas; quem edita num projeto com git ganha a própria branch, e juntar espera o seu clique.",
                    cx,
                )
                .mb_0(),
            )
            .child(div().flex().child(new))
            .when(!waiting.is_empty(), |d| {
                d.child(section(&format!("Esperando você · {}", plural(waiting.len(), "pedido", "pedidos")), cx))
                    .children(waiting)
            })
            .child(body);
        page("teams", content).into_any_element()
    }
}
