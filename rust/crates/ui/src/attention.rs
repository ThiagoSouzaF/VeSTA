//! Quando o VeSTA precisa da pessoa: o ícone pisca se ela está em outra janela, e fechar com processos
//! acompanhados pergunta antes.

use std::{cell::Cell, rc::Rc};

use gpui_kit::*;
use vesta_contract::{
    Event,
    chat::{FollowingChats, PermissionStatus},
    event::Domain,
};
use vesta_hub::Hub;

use crate::{bridge, kit::confirm, native};

pub fn watch(hub: &Hub, window: &mut Window, cx: &mut App) {
    let following = Rc::new(Cell::new(0));
    let count = following.clone();
    let (hub, mut events) = (hub.clone(), bridge::events(cx));
    window
        .spawn(cx, async move |cx| {
            loop {
                let list = hub.ask(FollowingChats).await.unwrap_or_default();
                count.set(list.len());
                loop {
                    match events.recv().await {
                        None => return,
                        Some(Event::Changed(Domain::Following)) => break,
                        Some(Event::Permission(p)) if p.status == PermissionStatus::Pending => {
                            let _ = cx.update(|window, _| native::flash(window));
                        }
                        Some(_) => {}
                    }
                }
            }
        })
        .detach();
    window.on_window_should_close(cx, move |window, cx| {
        match following.get() {
            0 => cx.quit(),
            count => {
                confirm("Fechar o VeSTA?", &warning(count), "Fechar mesmo assim", window, cx, |cx| cx.quit())
            }
        }
        following.get() == 0
    });
}

fn warning(count: usize) -> String {
    let chats = if count == 1 { "conversa está" } else { "conversas estão" };
    format!(
        "{count} {chats} acompanhando processos em segundo plano. Ao fechar o VeSTA o acompanhamento termina: os \
         processos continuam rodando, mas ninguém avisará quando acabarem."
    )
}
