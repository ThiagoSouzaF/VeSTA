//! Criar ou mudar um agent. O formulário guarda o que foi escolhido em `input`; os textos, nos campos.

use gpui_kit::{
    component::input::{InputEvent, InputState, TextareaState},
    *,
};
use vesta_contract::{
    Event,
    agents::{AgentInput, SaveAgent, ScheduleKind},
    ai::{Connection, Connections, Mode, Provider},
    event::Domain,
    project::{Project, Projects},
    skills::{SkillMeta, Skills},
};

use crate::bridge::{ask, listen, notify, request};

pub enum Closed {
    Saved(String),
    /// O agent que estava sendo mudado, para voltar a ele.
    Cancelled(Option<String>),
}
impl EventEmitter<Closed> for AgentForm {}

pub struct AgentForm {
    pub(super) id: Option<String>,
    pub(super) input: AgentInput,
    pub(super) name: Entity<InputState>,
    pub(super) prompt: Entity<TextareaState>,
    pub(super) criteria: Entity<TextareaState>,
    pub(super) time: Entity<InputState>,
    pub(super) projects: Vec<Project>,
    pub(super) connections: Vec<Connection>,
    pub(super) skills: Vec<SkillMeta>,
    pub(super) saving: bool,
    _watch: Subscription,
}

pub(super) fn valid_time(text: &str) -> bool {
    let Some((h, m)) = text.split_once(':') else { return false };
    let under = |part: &str, limit: u32| part.parse::<u32>().is_ok_and(|n| n < limit);
    h.len() == 2 && m.len() == 2 && under(h, 24) && under(m, 60)
}

pub(super) fn timed(kind: ScheduleKind) -> bool {
    matches!(kind, ScheduleKind::Daily | ScheduleKind::Weekdays | ScheduleKind::Weekly)
}

fn area(text: String, hint: &'static str, window: &mut Window, cx: &mut App) -> Entity<TextareaState> {
    cx.new(|cx| {
        let mut area = TextareaState::new(window, cx).placeholder(hint);
        area.set_value(text, window, cx);
        area
    })
}

impl AgentForm {
    pub fn new(id: Option<String>, start: AgentInput, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Ex.: Bom dia do projeto")
                .default_value(start.name.clone())
        });
        let prompt = area(
            start.prompt.clone(),
            "Escreva como pediria num chat. Pode chamar uma skill com /nome.",
            window,
            cx,
        );
        let criteria = area(start.criteria.join("\n"), "O painel abre sem erro", window, cx);
        let time = cx.new(|cx| {
            InputState::new(window, cx).placeholder("08:30").default_value(start.schedule.time.clone())
        });
        // A frase com a próxima vez acompanha a hora enquanto é escrita.
        let watch = cx.subscribe(&time, |this: &mut Self, time, event: &InputEvent, cx| {
            let text = time.read(cx).value().trim().to_owned();
            if matches!(event, InputEvent::Change) && valid_time(&text) {
                this.input.schedule.time = text;
                cx.notify();
            }
        });
        listen(cx, |this: &mut Self, event, cx| match event {
            Event::Changed(Domain::Connections) => this.load_ais(cx),
            Event::Changed(Domain::Projects) => this.load_projects(cx),
            Event::Changed(Domain::Skills) => this.load_skills(cx),
            _ => {}
        });
        window.focus(&name.read(cx).focus_handle(cx), cx);
        let mut this = Self {
            id,
            input: start,
            name,
            prompt,
            criteria,
            time,
            projects: Vec::new(),
            connections: Vec::new(),
            skills: Vec::new(),
            saving: false,
            _watch: watch,
        };
        this.load_ais(cx);
        this.load_projects(cx);
        this.load_skills(cx);
        this
    }

    fn load_ais(&mut self, cx: &mut Context<Self>) {
        ask(Connections::default(), cx, |this: &mut Self, connections, cx| {
            let installed = |p: Provider| connections.iter().any(|c| c.provider == p && c.exe.is_some());
            // Um agent novo começa numa IA que existe aqui.
            if this.id.is_none()
                && !installed(this.input.provider)
                && let Some(first) = connections.iter().find(|c| c.exe.is_some())
            {
                this.set_provider(first.provider);
            }
            this.connections = connections;
            cx.notify();
        });
    }

    fn load_projects(&mut self, cx: &mut Context<Self>) {
        ask(Projects, cx, |this: &mut Self, projects, cx| {
            this.projects = projects;
            cx.notify();
        });
    }

    fn load_skills(&mut self, cx: &mut Context<Self>) {
        ask(Skills, cx, |this: &mut Self, overview, cx| {
            this.skills = overview.skills.into_iter().filter(|s| s.enabled).collect();
            this.skills.sort_by(|a, b| a.name.cmp(&b.name));
            cx.notify();
        });
    }

    pub(super) fn set_provider(&mut self, provider: Provider) {
        if self.input.provider != provider {
            (self.input.provider, self.input.model) = (provider, String::new());
        }
        // O Drael não sabe parar para perguntar.
        if provider == Provider::Drael && self.input.mode == Mode::Ask {
            self.input.mode = Mode::Read;
        }
    }

    /// Muda uma escolha e redesenha.
    pub(super) fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Self)) {
        change(self);
        cx.notify();
    }

    pub(super) fn cancel(&mut self, cx: &mut Context<Self>) {
        cx.emit(Closed::Cancelled(self.id.clone()));
    }

    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        let mut input = self.input.clone();
        input.name = self.name.read(cx).value().to_string();
        input.prompt = self.prompt.read(cx).value().to_string();
        input.criteria = self.criteria.read(cx).value().lines().map(str::to_owned).collect();
        if timed(input.schedule.kind) && !valid_time(self.time.read(cx).value().trim()) {
            return notify("Escreva a hora assim: 08:30.", cx);
        }
        self.saving = true;
        cx.notify();
        let reply = request(SaveAgent { id: self.id.clone(), input }, cx);
        cx.spawn(async move |this, cx| {
            let reply = reply.await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                match reply {
                    Ok(agent) => cx.emit(Closed::Saved(agent.id)),
                    // O que foi escrito continua na tela para a pessoa tentar de novo.
                    Err(error) => notify(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
