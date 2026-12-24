//! A situação do servidor de memória, numa linha.

use gpui_kit::{assets::IconName, prelude::FluentBuilder, *};
use vesta_contract::{
    Event,
    event::Domain,
    memory::{MemoryStatus, Status as Server},
};

use crate::{
    bridge::{ask, listen},
    format::plural,
    kit::{hud, icon, icon_button},
    paint,
    theme::ActiveInk,
};

pub struct Status {
    server: Option<Server>,
}

impl Status {
    pub fn new(cx: &mut Context<Self>) -> Self {
        listen(cx, |this, event, cx| {
            if matches!(event, Event::Changed(Domain::Memory)) {
                this.load(cx);
            }
        });
        let mut this = Self { server: None };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        ask(MemoryStatus, cx, |this, server, cx| {
            this.server = Some(server);
            cx.notify();
        });
    }
}

impl Render for Status {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let Some(server) = &self.server else {
            return hud("Verificando o servidor…").text_color(ink.muted).into_any_element();
        };
        let mut facts = Vec::new();
        if server.open_sessions > 0 {
            facts.push(plural(server.open_sessions, "conversa em andamento", "conversas em andamento"));
        }
        if server.spool_pending > 0 {
            facts.push(plural(server.spool_pending, "envio na fila", "envios na fila"));
        }
        let problem = server.error.clone().or_else(|| server.session_error.clone());
        let label = if server.connected { "Memória ligada" } else { "Memória fora do ar" };
        let mark = if server.connected { IconName::Check } else { IconName::TriangleAlert };
        div()
            .flex()
            .items_center()
            .justify_end()
            .gap_3()
            .min_w_0()
            .child(hud(facts.join(" · ")).text_color(ink.faint).truncate())
            .child(
                div()
                    .id("memory-server")
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .border_1()
                    .border_color(ink.ink)
                    .when(!server.connected, |d| d.child(paint::hatch(ink.ink).w(px(8.)).h(px(16.))))
                    .child(icon(mark).text_color(ink.ink))
                    .child(hud(label).text_color(ink.ink).font_weight(FontWeight::BOLD))
                    .when_some(problem, |d, problem| {
                        d.tooltip(move |window, cx| {
                            component::tooltip::Tooltip::new(problem.clone()).build(window, cx)
                        })
                    }),
            )
            .child(icon_button("memory-check", IconName::RefreshCw, "Verificar de novo", cx).on_click(
                cx.listener(|this, _, _, cx| {
                    this.server = None;
                    this.load(cx);
                    cx.notify();
                }),
            ))
            .into_any_element()
    }
}
