//! Um agent aberto: o que dá para fazer com ele, o pedido, as execuções e o que aprendeu.

use std::rc::Rc;

use gpui_kit::{
    component::{input::InputState, switch::Switch},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    agents::{Agent, AgentInput, DeleteAgent, RunAgent, ToggleAgent, describe_schedule},
    chat::StopChat,
    refine::Target,
};

use super::{AgentsScreen, Around, words};
use crate::{
    bridge::tell,
    kit::{button, button_off, hud, panel, section, segmented, warning},
    nav::{self, Route},
    theme::ActiveInk,
};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Task,
    Runs,
    Learning,
}

pub struct AgentView {
    pub(super) agent: Agent,
    pub(super) around: Rc<Around>,
    tab: Tab,
    /// O campo de ensinar nasce no primeiro desenho do aprendizado, que é quem tem a janela.
    pub(super) teach: Option<(Entity<InputState>, Subscription)>,
    /// O campo é limpo no próximo desenho.
    pub(super) clear_teach: bool,
    screen: WeakEntity<AgentsScreen>,
    /// "Apagar" foi clicado: a pergunta abre no lugar.
    deleting: bool,
}

impl AgentView {
    pub fn new(agent: Agent, around: Rc<Around>, screen: WeakEntity<AgentsScreen>) -> Self {
        let tab = if agent.runs.is_empty() { Tab::Task } else { Tab::Runs };
        Self { agent, around, tab, teach: None, clear_teach: false, screen, deleting: false }
    }

    pub fn id(&self) -> &str {
        &self.agent.id
    }

    pub fn set_agent(&mut self, agent: Agent, cx: &mut Context<Self>) {
        self.agent = agent;
        cx.notify();
    }

    pub fn set_around(&mut self, around: Rc<Around>, cx: &mut Context<Self>) {
        self.around = around;
        cx.notify();
    }

    fn actions(&self, cx: &Context<Self>) -> Div {
        let agent = &self.agent;
        let id = agent.id.clone();
        let row = div().flex().flex_wrap().items_center().gap_2();
        let row = match agent.runs.first().filter(|r| words::is_running(r)) {
            Some(run) => {
                // Durante a conferência quem trabalha é o outro chat.
                let check = run.check_chat_id.clone().filter(|_| run.phase.as_deref() == Some("check"));
                let chat = check.or_else(|| run.chat_id.clone());
                row.children(chat.map(|chat| {
                    let stop = chat.clone();
                    let waits = words::status_of(agent, &self.around.waiting) == words::Status::Waiting;
                    let follow = if waits { "Aprovar na conversa" } else { "Acompanhar" };
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            button("stop-agent", "Parar", true, cx)
                                .on_click(move |_, _, cx| tell(StopChat(stop.clone()), cx)),
                        )
                        .child(button("follow-agent", follow, false, cx).on_click(move |_, _, cx| {
                            nav::go(Route::Chat { chat: Some(chat.clone()), project: None }, cx)
                        }))
                }))
            }
            // Quem está instalado em outro lugar só roda por lá.
            None if agent.installed_somewhere() => row,
            None => row.child(
                button("run-agent", "Rodar agora", true, cx)
                    .on_click(move |_, _, cx| tell(RunAgent(id.clone()), cx)),
            ),
        };
        let screen = self.screen.clone();
        let edit = agent.clone();
        let refine = Route::Refine(Target::agent(&agent.id));
        row.child(button("edit-agent", "Editar", false, cx).on_click(move |_, window, cx| {
            let edit = edit.clone();
            let _ = screen.update(cx, |screen, cx| {
                let input = AgentInput::from(&edit);
                screen.edit(Some(edit), input, window, cx);
            });
        }))
        .child(
            button("refine-agent", "Refinar", agent.proposal.is_some(), cx)
                .on_click(move |_, _, cx| nav::go(refine.clone(), cx)),
        )
        .child(div().flex_1())
        .child(self.delete(cx))
    }

    fn delete(&self, cx: &Context<Self>) -> AnyElement {
        if self.agent.is_running() {
            return button_off("Apagar", cx).into_any_element();
        }
        button("delete-agent", "Apagar", false, cx)
            .on_click(cx.listener(|this, _, _, cx| {
                this.deleting = true;
                cx.notify();
            }))
            .into_any_element()
    }

    fn ask_delete(&self, cx: &Context<Self>) -> Div {
        let id = self.agent.id.clone();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(warning(
                "Apagar este agent? O diário e as lições se perdem. As conversas das execuções voltam para Conversas.",
                cx,
            ))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(button("keep-agent", "Manter agent", false, cx).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.deleting = false;
                            cx.notify();
                        },
                    )))
                    .child(
                        button("confirm-delete", "Apagar de vez", true, cx)
                            .on_click(move |_, _, cx| tell(DeleteAgent(id.clone()), cx)),
                    ),
            )
    }

    fn head(&self, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let agent = &self.agent;
        let status = words::status_of(agent, &self.around.waiting);
        let id = agent.id.clone();
        let toggle = Switch::new("agent-enabled")
            .checked(agent.enabled)
            .on_click(move |on, _, cx| tell(ToggleAgent { id: id.clone(), enabled: *on }, cx));
        div()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(ink.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(rems(1.3))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink.ink)
                            .child(agent.name.clone()),
                    )
                    // "Desligado" já está ao lado da chave.
                    .when(status != words::Status::Off, |d| {
                        d.child(crate::kit::tag(status.label(), status.loud(), cx))
                    })
                    .child(hud(if agent.enabled { "ligado" } else { "desligado" }).text_color(ink.muted))
                    .child(toggle),
            )
            .child(self.actions(cx))
            .when(self.deleting && !self.agent.is_running(), |d| d.child(self.ask_delete(cx)))
    }

    fn task(&self, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let agent = &self.agent;
        let now = vesta_contract::now();
        let project = self.around.projects.iter().find(|p| Some(&p.id) == agent.project_id.as_ref());
        let mut who = agent.provider.name().to_owned();
        if !agent.model.is_empty() {
            who = format!("{who} · {}", agent.model);
        }
        let mut schedule = describe_schedule(&agent.schedule);
        if let Some(at) = agent.next_run_at.filter(|_| agent.enabled) {
            schedule = format!("{schedule} · próxima {}", words::when(at, now));
        }
        let yes = |on: bool| if on { "sim" } else { "não" };
        let mut facts = vec![
            ("Quem faz", who),
            ("Onde", project.map_or("Espaço pessoal".into(), |p| p.name.clone())),
            ("Quando", schedule),
            ("Pode", agent.mode.name().into()),
            ("Usa", format!("memória: {} · outras skills: {}", yes(agent.memory), yes(agent.skills))),
            ("Conferência", if agent.check { "outra IA confere o ok" } else { "desligada" }.into()),
        ];
        if !agent.skill_names.is_empty() {
            facts.push((
                "Skills",
                agent.skill_names.iter().map(|s| format!("/{s}")).collect::<Vec<_>>().join(" "),
            ));
        }
        let facts = facts.into_iter().map(|(name, value)| {
            div()
                .flex()
                .gap_3()
                .child(hud(name).w(px(100.)).flex_none().text_color(ink.muted))
                .child(div().flex_1().min_w_0().child(value))
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().p_3().bg(ink.bg).border_l_4().border_color(ink.ink).child(agent.prompt.clone()))
            .child(div().flex().flex_col().gap_1().children(facts))
            .when(!agent.criteria.is_empty(), |d| {
                let items = agent.criteria.iter().map(|c| div().child(format!("– {c}")));
                d.child(div().flex().flex_col().gap_1().child(section("Pronto quando", cx)).children(items))
            })
            .when(agent.installed_somewhere(), |d| {
                d.child(warning(
                    "Este agent está instalado para rodar com o VeSTA fechado: ele roda por lá.",
                    cx,
                ))
            })
    }
}

impl Render for AgentView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let learning = if words::to_review(&self.agent) > 0 { "Revisar •" } else { "Aprendeu" };
        let tabs = [(Tab::Task, "Tarefa"), (Tab::Runs, "Execuções"), (Tab::Learning, learning)];
        let this = cx.entity();
        let tabs = segmented("agent-tab", &tabs, self.tab, cx, move |tab, _, cx| {
            this.update(cx, |this, cx| {
                this.tab = tab;
                cx.notify();
            });
        });
        let body = match self.tab {
            Tab::Task => self.task(cx).into_any_element(),
            Tab::Runs => self.runs(cx).into_any_element(),
            Tab::Learning => self.learning(window, cx).into_any_element(),
        };
        panel(cx)
            .size_full()
            .flex()
            .flex_col()
            .child(self.head(cx))
            .child(div().flex().px_4().pt_3().border_color(ink.border).child(tabs))
            .child(
                div().flex_1().min_h_0().child(
                    div()
                        .id(SharedString::from(format!("agent-body-{}", self.tab as u8)))
                        .size_full()
                        .overflow_y_scroll()
                        .p_4()
                        .child(body),
                ),
            )
    }
}
