//! Uma equipe aberta: o topo com os controles e, embaixo, a mesa, o quadro, as mensagens ou a conversa.

use std::collections::BTreeMap;

use gpui_kit::{prelude::FluentBuilder, *};
use vesta_contract::{
    Event,
    event::Domain,
    project::{Project, Projects},
    teams::*,
};

use super::{board, form, head, log, stage, talk};
use crate::{
    bridge::{ask, listen, request},
    kit::{button, column, empty, page, panel, segmented},
    nav::{self, Route},
};

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Desk,
    Board,
    Log,
    Talk,
}

pub struct TeamView {
    id: String,
    pub team: Option<Team>,
    /// Já perguntou: sem equipe depois disso, ela não existe mais.
    loaded: bool,
    projects: Vec<Project>,
    pub ahead: BTreeMap<String, u32>,
    pub tab: Tab,
    stage: Entity<stage::Stage>,
    talk: Entity<talk::Talk>,
    form: Option<(Entity<form::TeamForm>, Subscription)>,
    _watch: Subscription,
}

impl TeamView {
    pub fn new(id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        listen(cx, |this: &mut Self, event, cx| match event {
            Event::Changed(Domain::Teams) => this.load(cx),
            Event::Changed(Domain::Projects) => this.load_projects(cx),
            _ => {}
        });
        let stage = cx.new(|_| stage::Stage::default());
        let talk = cx.new(|cx| talk::Talk::new(window, cx));
        let watch = cx.subscribe(&stage, |this: &mut Self, _, event: &stage::TalkTo, cx| {
            this.talk_to(event.0.clone(), cx);
        });
        let mut this = Self {
            id,
            team: None,
            loaded: false,
            projects: Vec::new(),
            ahead: BTreeMap::new(),
            tab: Tab::Desk,
            stage,
            talk,
            form: None,
            _watch: watch,
        };
        this.load(cx);
        this.load_projects(cx);
        this
    }

    /// Pela lista: depois de apagar, uma equipe que sumiu não é um erro.
    fn load(&mut self, cx: &mut Context<Self>) {
        ask(Teams, cx, |this: &mut Self, teams, cx| {
            this.team = teams.into_iter().find(|t| t.id == this.id);
            this.loaded = true;
            if let Some(team) = this.team.clone() {
                this.stage.update(cx, |stage, cx| stage.set_team(team.clone(), cx));
                this.talk.update(cx, |talk, cx| talk.set_team(team.clone(), cx));
                this.load_ahead(&team, cx);
            }
            cx.notify();
        });
    }

    fn load_ahead(&mut self, team: &Team, cx: &mut Context<Self>) {
        if team.members.iter().all(|m| m.branch.is_none()) {
            return;
        }
        let reply = request(TeamBranches(team.id.clone()), cx);
        cx.spawn(async move |this, cx| {
            // Sem a contagem (projeto fora do lugar, git ausente) a mesa só fica sem o botão de juntar.
            let Ok(ahead) = reply.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.stage.update(cx, |stage, cx| stage.set_ahead(ahead.clone(), cx));
                this.ahead = ahead;
                cx.notify();
            });
        })
        .detach();
    }

    fn load_projects(&mut self, cx: &mut Context<Self>) {
        ask(Projects, cx, |this: &mut Self, projects, cx| (this.projects = projects, cx.notify()).1);
    }

    pub fn talk_to(&mut self, who: String, cx: &mut Context<Self>) {
        self.tab = Tab::Talk;
        self.talk.update(cx, |talk, cx| talk.show(who, cx));
        cx.notify();
    }

    pub fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(team) = &self.team else { return };
        let form = cx.new(|cx| form::TeamForm::new(Some(team), window, cx));
        let watch = cx.subscribe(&form, |this: &mut Self, _, _: &form::Closed, cx| {
            this.form = None;
            cx.notify();
        });
        self.form = Some((form, watch));
        cx.notify();
    }

    fn tabs(&self, team: &Team, cx: &Context<Self>) -> Div {
        let this = cx.entity();
        let options =
            [(Tab::Desk, "Mesa"), (Tab::Board, "Quadro"), (Tab::Log, "Mensagens"), (Tab::Talk, "Conversar")];
        let tabs = segmented("team-tabs", &options, self.tab, cx, move |tab, _, cx| {
            this.update(cx, |this, cx| {
                this.tab = tab;
                this.talk.update(cx, |talk, _| talk.reveal());
                cx.notify();
            });
        });
        let waiting = team.open_asks().count();
        div().flex().items_center().gap_2().child(tabs).child(div().flex_1()).when(waiting > 0, |d| {
            d.child(
                button("team-waiting", format!("★ {waiting} esperando você"), true, cx)
                    .on_click(cx.listener(|this, _, _, cx| this.talk_to(HUMAN.into(), cx))),
            )
        })
    }
}

impl Render for TeamView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((form, _)) = &self.form {
            return page("team-edit", form.clone()).into_any_element();
        }
        let Some(team) = &self.team else {
            let body = if self.loaded {
                empty("Esta equipe não existe mais.", "Volte para a lista de equipes.", cx).into_any_element()
            } else {
                panel(cx).p_6().child("Carregando…").into_any_element()
            };
            let back = button("all-teams", "Todas as equipes", false, cx)
                .on_click(|_, _, cx| nav::go(Route::Teams(None), cx));
            let content = div().flex().flex_col().gap_3().child(div().flex().child(back)).child(body);
            return page("team-missing", content).into_any_element();
        };
        let project = self.projects.iter().find(|p| p.id == team.project_id);
        let header = div()
            .flex()
            .flex_col()
            .gap_3()
            .pb_3()
            .child(head::view(team, project, cx))
            .child(self.tabs(team, cx));
        let body = match self.tab {
            Tab::Desk => self.stage.clone().into_any_element(),
            Tab::Board => board::view(team, cx).into_any_element(),
            Tab::Log => log::view(team, cx).into_any_element(),
            Tab::Talk => self.talk.clone().into_any_element(),
        };
        column(header, body).pt_5().into_any_element()
    }
}
