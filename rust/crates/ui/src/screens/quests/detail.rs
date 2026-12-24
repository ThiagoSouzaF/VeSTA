//! Uma quest aberta: os controles, o objetivo, o planejamento, o plano e o diário.

use std::collections::HashSet;

use gpui_kit::{prelude::FluentBuilder, *};
use vesta_contract::{
    Event,
    ai::{Connection, Connections, Provider},
    event::Domain,
    project::{Project, Projects},
    quests::*,
};

use super::{bits, step_form};
use crate::{
    bridge::{ask, listen, tell},
    format::moment,
    kit::{button, button_off, chapter, confirm, empty, hud, page, panel, section, warning},
    nav::{self, Route},
    theme::{ActiveInk, MONO},
};

/// Linhas do diário antes de "Ver tudo".
const LOG_SHOWN: usize = 8;

pub struct Detail {
    id: String,
    quest: Option<Quest>,
    /// Já perguntou: sem quest depois disso, ela não existe mais.
    loaded: bool,
    projects: Vec<Project>,
    pub connections: Vec<Connection>,
    /// A etapa sendo mudada (`None`: uma nova), no lugar dela.
    pub form: Option<(Option<String>, Entity<step_form::StepForm>, Subscription)>,
    /// As etapas com o resultado inteiro à mostra.
    pub open: HashSet<String>,
    all_log: bool,
    /// Quem planeja de novo, se a pessoa trocar.
    pub planner: Option<(Provider, String)>,
}

impl Detail {
    pub fn new(id: String, _: &mut Window, cx: &mut Context<Self>) -> Self {
        listen(cx, |this: &mut Self, event, cx| {
            if matches!(event, Event::Changed(Domain::Quests)) {
                this.load(cx);
            }
        });
        ask(Projects, cx, |this: &mut Self, projects, cx| (this.projects = projects, cx.notify()).1);
        ask(Connections::default(), cx, |this: &mut Self, connections, cx| {
            this.connections = connections;
            cx.notify();
        });
        let mut this = Self {
            id,
            quest: None,
            loaded: false,
            projects: Vec::new(),
            connections: Vec::new(),
            form: None,
            open: HashSet::new(),
            all_log: false,
            planner: None,
        };
        this.load(cx);
        this
    }

    /// Pela lista, e não por `GetQuest`: depois de excluir, uma quest que sumiu não é um erro.
    fn load(&mut self, cx: &mut Context<Self>) {
        ask(Quests, cx, |this: &mut Self, quests, cx| {
            this.quest = quests.into_iter().find(|q| q.id == this.id);
            this.loaded = true;
            cx.notify();
        });
    }

    pub fn edit(&mut self, step: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(quest) = &self.quest else { return };
        let form =
            cx.new(|cx| step_form::StepForm::new(quest, step.as_deref(), &self.connections, window, cx));
        let watch = cx.subscribe(&form, |this: &mut Self, _, _: &step_form::Closed, cx| {
            this.form = None;
            cx.notify();
        });
        self.form = Some((step, form, watch));
        cx.notify();
    }

    fn controls(&self, quest: &Quest, cx: &Context<Self>) -> Div {
        let status = quest.status;
        let planning = quest.planning_running();
        let id = quest.id.clone();
        let project = quest.project_id.clone();
        let chat =
            button("quest-chat", "Chat da quest", false, cx).on_click(cx.listener(move |_, _, _, cx| {
                let project = project.clone();
                ask(QuestChat(id.clone()), cx, move |_, chat, cx| {
                    nav::go(Route::Chat { chat: Some(chat), project }, cx)
                });
            }));
        let mut row = div().flex().flex_wrap().gap_2().child(chat);
        if status == QuestStatus::Draft {
            row = row.child(if planning || quest.steps.is_empty() {
                button_off("Iniciar", cx).into_any_element()
            } else {
                let id = quest.id.clone();
                button("start-quest", "Iniciar", true, cx)
                    .on_click(move |_, _, cx| tell(StartQuest(id.clone()), cx))
                    .into_any_element()
            });
        }
        if status == QuestStatus::Running {
            let id = quest.id.clone();
            row = row.child(
                button("pause-quest", "Pausar", false, cx)
                    .on_click(move |_, _, cx| tell(PauseQuest(id.clone()), cx)),
            );
        }
        if status == QuestStatus::Paused {
            let id = quest.id.clone();
            row = row.child(
                button("resume-quest", "Retomar", true, cx)
                    .on_click(move |_, _, cx| tell(ResumeQuest(id.clone()), cx)),
            );
        }
        if matches!(status, QuestStatus::Running | QuestStatus::Paused) || planning {
            let id = quest.id.clone();
            row = row.child(button("cancel-quest", "Cancelar quest", false, cx).on_click(
                move |_, window, cx| {
                    let id = id.clone();
                    confirm(
                        "Cancelar esta quest?",
                        "As etapas em andamento são interrompidas. Não dá para retomar.",
                        "Cancelar quest",
                        window,
                        cx,
                        move |cx| tell(CancelQuest(id), cx),
                    );
                },
            ));
        }
        if status != QuestStatus::Running && !planning {
            let id = quest.id.clone();
            row = row.child(button("delete-quest", "Excluir", false, cx).on_click(move |_, window, cx| {
                let id = id.clone();
                confirm(
                    "Excluir esta quest?",
                    "O plano e o diário são apagados. Não dá para desfazer.",
                    "Excluir",
                    window,
                    cx,
                    move |cx| {
                        tell(DeleteQuest(id), cx);
                        nav::replace(Route::Quests(None), cx);
                    },
                );
            }));
        }
        row
    }

    fn header(&self, quest: &Quest, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let project = self.projects.iter().find(|p| Some(&p.id) == quest.project_id.as_ref());
        let place = project.map_or("Espaço pessoal", |p| p.name.as_str());
        let progress = quest.progress();
        let line = format!(
            "{place} · {} · até {} ao mesmo tempo",
            bits::progress_text(progress),
            quest.max_parallel
        );
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div().flex().child(
                    button("all-quests", "Todas as quests", false, cx)
                        .on_click(|_, _, cx| nav::go(Route::Quests(None), cx)),
                ),
            )
            .child(chapter(3, "Quest", cx))
            .child(
                div()
                    .text_size(rems(1.9))
                    .line_height(relative(1.15))
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink.ink)
                    .child(quest.title.clone()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(bits::status_tag(quest, cx))
                    .child(div().flex_1().min_w_0().text_color(ink.muted).child(line)),
            )
            .child(self.controls(quest, cx))
            .child(bits::progress_bar(progress, cx))
    }

    fn goal(&self, quest: &Quest, cx: &App) -> Div {
        let ink = cx.ink();
        let block = |label: &str, text: &str| {
            div().flex().flex_col().gap_1().child(hud(label).text_color(ink.muted)).child(text.to_owned())
        };
        panel(cx)
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(block("Objetivo", &quest.goal))
            .when(!quest.guidelines.is_empty(), |d| d.child(block("Diretrizes", &quest.guidelines)))
    }

    fn journal(&self, quest: &Quest, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let shown = if self.all_log { quest.log.len() } else { LOG_SHOWN };
        let lines = quest.log.iter().rev().take(shown).map(|entry| {
            div()
                .flex()
                .gap_3()
                .text_sm()
                .child(
                    div()
                        .flex_none()
                        .w(px(140.))
                        .font_family(MONO)
                        .text_color(ink.faint)
                        .child(moment(entry.at)),
                )
                .child(div().flex_1().min_w_0().child(entry.text.clone()))
        });
        let more = (quest.log.len() > LOG_SHOWN).then(|| {
            let label = if self.all_log { "Ver menos" } else { "Ver o diário todo" };
            div().flex().child(button("toggle-log", label, false, cx).on_click(cx.listener(
                |this, _, _, cx| {
                    this.all_log = !this.all_log;
                    cx.notify();
                },
            )))
        });
        div().flex().flex_col().gap_2().child(section("Diário", cx)).children(lines).children(more)
    }
}

impl Render for Detail {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(quest) = &self.quest else {
            let body = if self.loaded {
                empty("Esta quest não existe mais.", "Volte para a lista de quests.", cx).into_any_element()
            } else {
                panel(cx).p_6().child("Carregando…").into_any_element()
            };
            let back = button("all-quests", "Todas as quests", false, cx)
                .on_click(|_, _, cx| nav::go(Route::Quests(None), cx));
            let content = div().flex().flex_col().gap_3().child(div().flex().child(back)).child(body);
            return page("quest-missing", content).into_any_element();
        };
        let paused_by_error =
            quest.status == QuestStatus::Paused && quest.pause_reason == Some(PauseReason::Error);
        let summary = (quest.status == QuestStatus::Done && !quest.summary.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section("Resumo final", cx))
                .child(panel(cx).p_4().text_sm().child(quest.summary.clone()))
        });
        let content = div()
            .flex()
            .flex_col()
            .gap_5()
            .child(self.header(quest, cx))
            .when(paused_by_error, |d| {
                d.child(warning("Pausada por uma etapa com problema: tente de novo ou pule a etapa.", cx))
            })
            .child(self.goal(quest, cx))
            .children(self.planning(quest, cx))
            .children(summary)
            .child(self.plan(quest, cx))
            .child(self.journal(quest, cx));
        page("quest-detail", content).into_any_element()
    }
}
