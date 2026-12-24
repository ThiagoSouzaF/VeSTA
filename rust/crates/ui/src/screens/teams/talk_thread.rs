//! A conversa com um membro: os recados entre vocês e o que ele respondeu nos turnos do chat dele.

use std::sync::Arc;

use gpui_kit::{
    component::{input::Textarea, text::TextView},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    chat::{Message, Role},
    teams::*,
};

use super::talk::Talk;
use crate::{
    format::when,
    kit::{button, empty, hud},
    nav::{self, Route},
    paint,
    theme::ActiveInk,
};

struct Item {
    at: i64,
    head: String,
    text: String,
    mine: bool,
    /// O id da resposta do chat, que é desenhada como Markdown.
    turn: Option<String>,
}

impl Talk {
    /// Do mais antigo para o mais novo.
    fn items(&self, member: &Member) -> Vec<Item> {
        let between = |m: &&TeamMessage| {
            let (from, to) = (m.from.as_deref(), m.to.as_deref());
            m.kind != MessageKind::Note
                && ((from == Some(HUMAN) && to == Some(&member.id))
                    || (from == Some(&member.id) && to == Some(HUMAN)))
        };
        let messages = self.team.messages.iter().filter(between).map(|m| {
            let mine = m.from.as_deref() == Some(HUMAN);
            let who = if mine { "Você" } else { &member.name };
            Item {
                at: m.at,
                head: format!("{} · {who} · {}", when(m.at), m.kind.label()),
                text: m.text.clone(),
                mine,
                turn: None,
            }
        });
        let answered = |m: &&Arc<Message>| m.role == Role::Assistant && !m.text.trim().is_empty();
        let turns = self.messages.iter().filter(answered).map(|m| Item {
            at: m.created_at,
            head: format!("{} · resposta do turno", when(m.created_at)),
            text: m.text.clone(),
            mine: false,
            turn: Some(m.id.clone()),
        });
        let mut items: Vec<Item> = messages.chain(turns).collect();
        items.sort_by_key(|i| i.at);
        items
    }

    pub(super) fn thread(&self, member: &Member, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let place = match (&member.branch, &member.workdir) {
            (Some(branch), _) => format!("branch {branch}"),
            _ => "pasta do projeto".into(),
        };
        let open = member.chat_id.clone().map(|chat| {
            let project = Some(self.team.project_id.clone());
            button("open-member-chat", "Abrir no chat", false, cx).on_click(move |_, _, cx| {
                nav::go(Route::Chat { chat: Some(chat.clone()), project: project.clone() }, cx)
            })
        });
        let who = div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().w_full().truncate().child(format!("{} · {}", member.name, member.role)))
                    .child(
                        hud(format!("{} · {place}", self.team.state_of(member).label()))
                            .truncate()
                            .text_color(ink.faint),
                    ),
            )
            .children(open);
        let items = self.items(member);
        let none = items.is_empty().then(|| {
            let text = "Escreva abaixo: o agent lê a mensagem no próximo turno, com a equipe trabalhando.";
            empty("Nada entre vocês ainda.", text, cx)
        });
        let items = items.into_iter().map(|item| {
            let body = match &item.turn {
                Some(id) => TextView::markdown(SharedString::from(format!("turn-{id}")), item.text.clone())
                    .selectable(true)
                    .into_any_element(),
                None => div().w_full().child(item.text.clone()).into_any_element(),
            };
            let bubble = div()
                .relative()
                .max_w(relative(0.85))
                .px_3()
                .py_2()
                .when(item.mine, |d| d.text_color(ink.paper).child(paint::cut(ink.ink, None)))
                .when(!item.mine, |d| d.bg(ink.panel).border_1().border_color(ink.border))
                .child(div().relative().child(body));
            div()
                .flex()
                .flex_col()
                .gap_1()
                .when(item.mine, |d| d.items_end())
                .when(!item.mine, |d| d.items_start())
                .child(hud(item.head).text_color(ink.faint))
                .child(bubble)
        });
        let paused = self.team.status != TeamStatus::Running;
        let compose = div()
            .flex()
            .items_end()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(64.))
                    .child(Textarea::new(&self.input).h_full().accessibility_id("member-message")),
            )
            .child(
                button("send-member", "Enviar", true, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
            );
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(who)
            .child(
                div()
                    .id("talk-log")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(div().flex().flex_col().gap_3().children(none).children(items)),
            )
            .when(paused, |d| {
                d.child(
                    hud("A equipe não está trabalhando: a mensagem espera ela continuar")
                        .text_color(ink.muted),
                )
            })
            .child(compose)
    }
}
