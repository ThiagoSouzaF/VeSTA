//! Preferências: uma seção por assunto, cada uma dona do próprio estado.

mod backup;
mod drive;
mod general;
mod remote;
mod restore;
mod voice;

use gpui_kit::*;

use crate::{
    kit::{heading, hud, page, panel},
    theme::ActiveInk,
};
use backup::Backup;
use general::General;
use remote::Remote;
use voice::Voice;

pub struct SettingsScreen {
    general: Entity<General>,
    voice: Entity<Voice>,
    backup: Entity<Backup>,
    remote: Entity<Remote>,
}

impl SettingsScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            general: cx.new(General::new),
            voice: cx.new(Voice::new),
            backup: cx.new(|cx| Backup::new(window, cx)),
            remote: cx.new(|cx| Remote::new(window, cx)),
        }
    }
}

impl Render for SettingsScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        page(
            "settings",
            div()
                .flex()
                .flex_col()
                .child(heading(5, "Preferências", "Do seu jeito.", "O que você muda aqui vale na hora.", cx))
                .child(self.general.clone())
                .child(self.voice.clone())
                .child(self.backup.clone())
                .child(self.remote.clone()),
        )
    }
}

/// Um assunto: a etiqueta e o painel com as linhas dele.
fn section(title: &str, cx: &App) -> (Div, Div) {
    let label = hud(format!("// {title}")).mt_2().text_color(cx.ink().muted).font_weight(FontWeight::BOLD);
    (label, panel(cx).mt_2().mb_5())
}

/// Uma preferência: o que é à esquerda, o controle à direita.
fn row(title: &'static str, text: impl Into<SharedString>, control: impl IntoElement, cx: &App) -> Div {
    let ink = cx.ink();
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .p_4()
        .border_b_1()
        .border_color(ink.border)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::MEDIUM).text_color(ink.ink).child(title))
                .child(div().text_sm().text_color(ink.muted).child(text.into())),
        )
        .child(div().flex_none().child(control))
}

/// Uma linha de botões ou de um item da lista, sem título.
fn line(content: impl IntoElement) -> Div {
    div().flex().flex_wrap().items_center().gap_2().p_4().child(content)
}

/// Uma explicação solta, na largura toda.
fn note(text: impl Into<SharedString>, cx: &App) -> Div {
    div().px_4().pt_4().text_sm().text_color(cx.ink().muted).child(text.into())
}
