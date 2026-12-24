use gpui_kit::{assets::IconName, prelude::FluentBuilder, *};
use vesta_contract::ai::{Connection, Connections, OpenAiTerminal};

use crate::{
    bridge::{ask, tell},
    format::plural,
    kit::{button, heading, hud, icon, page, panel},
    paint,
    theme::ActiveInk,
};

pub struct ConnectionsScreen {
    found: Option<Vec<Connection>>,
}

impl ConnectionsScreen {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut this = Self { found: None };
        this.load(false, cx);
        this
    }

    fn load(&mut self, refresh: bool, cx: &mut Context<Self>) {
        self.found = self.found.take().filter(|_| !refresh);
        cx.notify();
        ask(Connections { refresh }, cx, |this, found, cx| {
            this.found = Some(found);
            cx.notify();
        });
    }
}

fn card(connection: &Connection, cx: &App) -> Div {
    let ink = cx.ink();
    let installed = connection.exe.is_some();
    let status = match (installed, connection.signed_in) {
        (false, _) => "Não encontrada neste computador",
        (true, Some(false)) => "Instalada, falta entrar na conta",
        (true, _) => "Pronta para usar",
    };
    let ready = installed && connection.signed_in != Some(false);
    panel(cx)
        .w(px(320.))
        .p_4()
        .flex()
        .flex_col()
        .gap_2()
        .when(ready, |d| d.child(paint::marks(ink.ink)))
        .child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink.ink)
                        .child(connection.provider.name()),
                )
                .child(icon(if ready { IconName::Check } else { IconName::X }).text_color(ink.muted)),
        )
        .child(div().text_color(if ready { ink.text } else { ink.muted }).child(status))
        .child(
            hud(if connection.version.is_empty() { "sem versão" } else { &connection.version })
                .text_color(ink.faint),
        )
        .when(!connection.models.is_empty(), |d| {
            d.child(hud(plural(connection.models.len(), "modelo", "modelos")).text_color(ink.faint))
        })
        .when(installed, |d| {
            let provider = connection.provider;
            let open = button(
                SharedString::from(format!("terminal-{}", provider.id())),
                "Abrir terminal",
                !ready,
                cx,
            )
            .on_click(move |_, _, cx| tell(OpenAiTerminal(provider), cx));
            d.child(div().flex().mt_2().child(open))
        })
}

impl Render for ConnectionsScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let again = button("refresh", "Procurar de novo", false, cx)
            .on_click(cx.listener(|this, _, _, cx| this.load(true, cx)));
        let list = match &self.found {
            None => div().text_color(ink.muted).child("Procurando as IAs instaladas…"),
            Some(found) => div().flex().flex_wrap().gap_4().children(found.iter().map(|c| card(c, cx))),
        };
        page(
            "connections",
            div()
                .child(heading(
                    4,
                    "Conexões",
                    "As IAs deste computador.",
                    "O VeSTA usa as contas em que você já entrou.",
                    cx,
                ))
                .child(list)
                .child(div().flex().mt_5().child(again)),
        )
    }
}
