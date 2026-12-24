//! Os agents: a lista à esquerda; à direita, o agent aberto ou o formulário.

mod detail;
mod fields;
mod form;
mod learning;
mod list;
mod runs;
mod templates;
mod when;
mod words;

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Duration,
};

use gpui_kit::{prelude::FluentBuilder, *};
use vesta_contract::{
    Event,
    agents::{Agent, AgentInput, Agents, SeeAgents},
    chat::{Chats, Messages, PermissionStatus},
    event::Domain,
    project::{Project, Projects},
};

use crate::{
    bridge::{ask, listen, tell},
    kit::{button, column, heading, hud},
    theme::ActiveInk,
};

/// O que a lista e o agent aberto precisam saber do resto do app.
#[derive(Clone, Default)]
pub struct Around {
    pub projects: Vec<Project>,
    /// Os chats que existem: uma execução antiga pode ter tido o chat apagado.
    pub chats: HashSet<String>,
    /// Os chats que esperam a licença da pessoa.
    pub waiting: HashSet<String>,
}

enum Pane {
    Empty,
    Agent(Entity<detail::AgentView>),
    /// A inscrição vive enquanto o formulário está aberto.
    Form(Entity<form::AgentForm>, #[allow(dead_code)] Subscription),
}

pub struct AgentsScreen {
    agents: Option<Vec<Agent>>,
    around: Rc<Around>,
    /// As novidades desta visita: o serviço é avisado na hora, mas a marca fica na tela.
    fresh: HashMap<String, u32>,
    pane: Pane,
    /// Agent recém-criado, para abrir quando a lista chegar.
    wanted: Option<String>,
    /// "em 25 min" continua verdade com a tela parada.
    _tick: Task<()>,
}

impl AgentsScreen {
    pub fn new(cx: &mut Context<Self>) -> Self {
        listen(cx, Self::on_event);
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(30)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let mut this = Self {
            agents: None,
            around: Rc::default(),
            fresh: HashMap::new(),
            pane: Pane::Empty,
            wanted: None,
            _tick: tick,
        };
        ask(Projects, cx, |this: &mut Self, projects, cx| this.around(cx, |a| a.projects = projects));
        this.load(cx);
        this
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Changed(Domain::Agents) => self.load(cx),
            Event::Changed(Domain::Projects) => {
                ask(Projects, cx, |this: &mut Self, projects, cx| this.around(cx, |a| a.projects = projects));
            }
            Event::Permission(permission) => {
                let chat = permission.chat_id;
                self.around(cx, |a| {
                    if permission.status == PermissionStatus::Pending {
                        a.waiting.insert(chat);
                    } else {
                        a.waiting.remove(&chat);
                    }
                });
            }
            _ => {}
        }
    }

    /// Muda o que cerca os agents e repassa ao que está aberto.
    fn around(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Around)) {
        change(Rc::make_mut(&mut self.around));
        if let Pane::Agent(view) = &self.pane {
            let around = self.around.clone();
            view.update(cx, |view, cx| view.set_around(around, cx));
        }
        cx.notify();
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        ask(Chats, cx, |this: &mut Self, chats, cx| {
            this.around(cx, |a| a.chats = chats.into_iter().map(|c| c.id).collect());
        });
        ask(Agents, cx, |this: &mut Self, agents, cx| this.show(agents, cx));
    }

    fn show(&mut self, agents: Vec<Agent>, cx: &mut Context<Self>) {
        let mut unseen = false;
        for agent in agents.iter().filter(|a| a.unseen > 0) {
            *self.fresh.entry(agent.id.clone()).or_default() += agent.unseen;
            unseen = true;
        }
        if unseen {
            tell(SeeAgents, cx);
        }
        for run in agents.iter().filter_map(|a| a.runs.first()).filter(|r| words::is_running(r)) {
            for chat in [&run.chat_id, &run.check_chat_id].into_iter().flatten() {
                self.check_waiting(chat.clone(), cx);
            }
        }
        let wanted = self.wanted.take();
        match &self.pane {
            Pane::Agent(view) => {
                let id = view.read(cx).id().to_owned();
                match agents.iter().find(|a| a.id == id) {
                    Some(agent) => view.update(cx, |view, cx| view.set_agent(agent.clone(), cx)),
                    // Foi apagado.
                    None => self.pane = Pane::Empty,
                }
            }
            Pane::Form(..) | Pane::Empty => {}
        }
        self.agents = Some(agents);
        if let Some(id) = wanted {
            self.open(&id, cx);
        } else if matches!(self.pane, Pane::Empty)
            && let Some(first) = self.agents.iter().flatten().next().map(|a| a.id.clone())
        {
            self.open(&first, cx);
        }
        cx.notify();
    }

    /// Um pedido de licença feito antes de a tela abrir só aparece nas mensagens.
    fn check_waiting(&mut self, chat: String, cx: &mut Context<Self>) {
        let request = Messages { chat: chat.clone(), before: None, limit: 2 };
        ask(request, cx, move |this: &mut Self, page, cx| {
            let pending = page
                .messages
                .iter()
                .flat_map(|m| &m.permissions)
                .any(|p| p.status == PermissionStatus::Pending);
            if pending {
                this.around(cx, |a| {
                    a.waiting.insert(chat);
                });
            }
        });
    }

    fn open(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(agent) = self.agents.iter().flatten().find(|a| a.id == id).cloned() else { return };
        let (around, screen) = (self.around.clone(), cx.entity().downgrade());
        self.pane = Pane::Agent(cx.new(|_| detail::AgentView::new(agent, around, screen)));
        cx.notify();
    }

    fn selected(&self, cx: &App) -> Option<String> {
        match &self.pane {
            Pane::Agent(view) => Some(view.read(cx).id().to_owned()),
            _ => None,
        }
    }

    /// `agent`: o que mudar; sem ele, um novo, que pode partir de um modelo.
    fn edit(&mut self, agent: Option<Agent>, start: AgentInput, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| form::AgentForm::new(agent.map(|a| a.id), start, window, cx));
        let watch = cx.subscribe(&form, |this, _, closed: &form::Closed, cx| {
            let id = match closed {
                form::Closed::Saved(id) => Some(id.clone()),
                form::Closed::Cancelled(id) => id.clone(),
            };
            this.pane = Pane::Empty;
            match (closed, id) {
                // A lista pode ainda não ter o agent novo.
                (form::Closed::Saved(_), id) => {
                    this.wanted = id;
                    this.load(cx);
                }
                (_, Some(id)) => this.open(&id, cx),
                (_, None) => this.load(cx),
            }
            cx.notify();
        });
        self.pane = Pane::Form(form, watch);
        cx.notify();
    }

    fn header(&self, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let summary = words::summary(self.agents.as_deref().unwrap_or_default(), &self.around.waiting);
        let new = button("new-agent", "Novo agent", true, cx).on_click(cx.listener(|this, _, window, cx| {
            this.edit(None, templates::blank(), window, cx);
        }));
        div()
            .child(heading(
                10,
                "Agents",
                "Trabalham enquanto você não está.",
                "Um pedido com nome que uma IA cumpre sozinha, na hora marcada ou quando você pedir.",
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .h(px(32.))
                    .mb_4()
                    .child(hud(summary).min_w_0().text_color(ink.muted))
                    // Com o formulário aberto, outro "novo" jogaria fora o que foi escrito.
                    .when(!matches!(self.pane, Pane::Form(..)), |d| d.child(div().flex_none().child(new))),
            )
    }
}

impl Render for AgentsScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = self.header(cx);
        let Some(agents) = &self.agents else { return column(header, hud("Abrindo os agents…")) };
        let body = match &self.pane {
            Pane::Form(form, _) => div().size_full().child(form.clone()),
            _ if agents.is_empty() => div().size_full().child(list::welcome(cx)),
            pane => {
                let right = match pane {
                    Pane::Agent(view) => Some(view.clone()),
                    _ => None,
                };
                div()
                    .size_full()
                    .flex()
                    .gap_3()
                    .child(self.list(cx))
                    .child(div().flex_1().min_w_0().h_full().children(right))
            }
        };
        column(header, body)
    }
}
