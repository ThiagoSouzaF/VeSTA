//! O que o agent aprendeu: as sugestões que esperam um sim, as lições por rever, as que valem e uma que a pessoa
//! ensina. Só as mantidas vão para as próximas execuções.

use gpui_kit::{
    assets::IconName,
    component::input::{Input, InputEvent, InputState},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::agents::{
    AnswerCriteria, AnswerSuggestion, EditLesson, Lesson, LessonAction, LessonStatus,
};

use super::{detail::AgentView, words};
use crate::{
    bridge::{ask, tell},
    kit::{button, hud, icon_button, section},
    theme::ActiveInk,
};

fn origin(from: &str) -> &str {
    match from {
        "run" => "numa execução",
        "chat" => "na conversa, com você",
        "person" => "você ensinou",
        "fixed" => "ao resolver um problema: já vale",
        other => other,
    }
}

impl AgentView {
    fn teach(&mut self, cx: &mut Context<Self>) {
        let Some((input, _)) = &self.teach else { return };
        let text = input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let change = EditLesson { id: self.agent.id.clone(), action: LessonAction::Add(text) };
        // Só limpa se o serviço aceitou: o texto de uma lição repetida continua na tela.
        ask(change, cx, |this, agent, cx| {
            this.clear_teach = true;
            this.set_agent(agent, cx);
        });
    }

    fn teach_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let (input, _) = self.teach.get_or_insert_with(|| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Ensine algo a este agent"));
            let watch = cx.subscribe(&input, |this: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.teach(cx);
                }
            });
            (input, watch)
        });
        let input = input.clone();
        if std::mem::take(&mut self.clear_teach) {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        input
    }

    pub(super) fn learning(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let input = self.teach_input(window, cx);
        let ink = cx.ink();
        let agent = &self.agent;
        let now = vesta_contract::now();
        let pending: Vec<_> = agent.lessons_with(LessonStatus::Pending).collect();
        let kept: Vec<_> = agent.lessons_with(LessonStatus::Kept).collect();

        let suggestion = agent.suggestion.as_ref().map(|s| {
            let (id, other) = (agent.id.clone(), agent.id.clone());
            let text = div().child(s.text.clone());
            let title = format!("Pedido sugerido pelo agent · {}", words::ago(s.at, now));
            self.offer(
                title,
                text,
                button("use-suggestion", "Usar este pedido", true, cx)
                    .on_click(move |_, _, cx| tell(AnswerSuggestion { id: id.clone(), accept: true }, cx)),
                button("drop-suggestion", "Recusar", false, cx).on_click(move |_, _, cx| {
                    tell(AnswerSuggestion { id: other.clone(), accept: false }, cx)
                }),
                cx,
            )
        });
        let criteria = agent.criteria_suggestion.as_ref().map(|s| {
            let (id, other) = (agent.id.clone(), agent.id.clone());
            let text = div().children(s.items.iter().map(|c| div().child(format!("– {c}"))));
            let title = format!("Critérios de pronto sugeridos · {}", words::ago(s.at, now));
            self.offer(
                title,
                text,
                button("use-criteria", "Usar estes critérios", true, cx)
                    .on_click(move |_, _, cx| tell(AnswerCriteria { id: id.clone(), accept: true }, cx)),
                button("drop-criteria", "Recusar", false, cx)
                    .on_click(move |_, _, cx| tell(AnswerCriteria { id: other.clone(), accept: false }, cx)),
                cx,
            )
        });
        let none = kept.is_empty() && pending.is_empty();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .children(suggestion)
            .children(criteria)
            .when(!pending.is_empty(), |d| {
                d.child(section("Para revisar", cx))
                    .children(pending.iter().map(|l| self.lesson(l, true, cx)))
            })
            .when(!kept.is_empty(), |d| {
                d.child(section("Valendo", cx)).children(kept.iter().map(|l| self.lesson(l, false, cx)))
            })
            .when(none, |d| {
                d.child(div().text_color(ink.muted).child(
                    "Nenhuma lição ainda. Quando errar, achar um caminho ou for corrigido na conversa, o agent propõe uma aqui.",
                ))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&input).id("teach-lesson")))
                    .child(
                        button("teach", "Ensinar", false, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.teach(cx))),
                    ),
            )
    }

    /// Uma sugestão do agent, que só vale com o sim.
    fn offer(&self, title: String, text: Div, yes: impl IntoElement, no: impl IntoElement, cx: &App) -> Div {
        let ink = cx.ink();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(ink.bg)
            .border_1()
            .border_color(ink.ink)
            .child(hud(title).text_color(ink.ink).font_weight(FontWeight::BOLD))
            .child(text)
            .child(div().flex().flex_wrap().gap_2().child(yes).child(no))
    }

    fn lesson(&self, lesson: &Lesson, pending: bool, cx: &App) -> Div {
        let ink = cx.ink();
        let act = |action: fn(String) -> LessonAction| {
            let (agent, id) = (self.agent.id.clone(), lesson.id.clone());
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                tell(EditLesson { id: agent.clone(), action: action(id.clone()) }, cx)
            }
        };
        let keep = pending.then(|| {
            button(SharedString::from(format!("keep-{}", lesson.id)), "Manter", false, cx)
                .on_click(act(LessonAction::Keep))
        });
        let drop = icon_button(
            SharedString::from(format!("drop-{}", lesson.id)),
            IconName::Trash,
            "Descartar lição",
            cx,
        )
        .on_click(act(LessonAction::Drop));
        div()
            .flex()
            .items_center()
            .gap_2()
            .pb_2()
            .border_b_1()
            .border_color(ink.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().child(lesson.text.clone()))
                    .child(div().text_xs().text_color(ink.muted).child(origin(&lesson.from).to_owned())),
            )
            .children(keep)
            .child(drop)
    }
}
