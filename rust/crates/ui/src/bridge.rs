//! A ponte entre as telas e o hub.

use anyhow::anyhow;
use gpui_kit::*;
use tokio::sync::mpsc::unbounded_channel;
use vesta_contract::{
    Event, Request,
    tools::{Notify, OpenScreen},
};
use vesta_hub::{Events, Hub};

use crate::nav;

struct Services {
    hub: Hub,
    notice: Entity<Notice>,
}
impl Global for Services {}

/// O último aviso para a pessoa. Quem mostra é a casca.
#[derive(Default)]
pub struct Notice(pub Option<SharedString>);

pub fn init(hub: Hub, cx: &mut App) {
    let notice = cx.new(|_| Notice::default());
    serve(&hub, cx);
    cx.set_global(Services { hub, notice });
}

/// O que os serviços pedem à interface: abrir uma tela ou dar um aviso.
fn serve(hub: &Hub, cx: &mut App) {
    let (send, mut asked) = unbounded_channel::<Box<dyn FnOnce(&mut App) + Send>>();
    let screens = send.clone();
    hub.serve(move |OpenScreen(screen)| {
        let sent = screens.send(Box::new(move |cx| nav::open_asked(screen, cx)));
        async move { sent.map_err(|_| anyhow!("O VeSTA está fechando")) }
    });
    hub.serve(move |Notify(text)| {
        let sent = send.send(Box::new(move |cx| notify(text, cx)));
        async move { sent.map_err(|_| anyhow!("O VeSTA está fechando")) }
    });
    cx.spawn(async move |cx| {
        while let Some(act) = asked.recv().await {
            cx.update(act);
        }
    })
    .detach();
}

pub fn notice(cx: &App) -> Entity<Notice> {
    cx.global::<Services>().notice.clone()
}

pub fn notify(text: impl Into<SharedString>, cx: &mut App) {
    let text = text.into();
    notice(cx).update(cx, |notice, cx| {
        notice.0 = Some(text);
        cx.notify();
    });
}

/// Faz um pedido e entrega a resposta à tela. Um erro vira aviso; se a tela já fechou, a resposta é descartada.
pub fn ask<T: 'static, R: Request>(
    request: R,
    cx: &mut Context<T>,
    then: impl FnOnce(&mut T, R::Reply, &mut Context<T>) + 'static,
) {
    let reply = cx.global::<Services>().hub.ask(request);
    cx.spawn(async move |this, cx| {
        let reply = reply.await;
        let _ = this.update(cx, |this, cx| match reply {
            Ok(reply) => then(this, reply, cx),
            Err(error) => notify(error.to_string(), cx),
        });
    })
    .detach();
}

/// Um pedido cuja resposta não interessa, só o erro.
pub fn tell<R: Request>(request: R, cx: &mut App) {
    let reply = cx.global::<Services>().hub.ask(request);
    cx.spawn(async move |cx| {
        if let Err(error) = reply.await {
            cx.update(|cx| notify(error.to_string(), cx));
        }
    })
    .detach();
}

/// Os eventos crus, para quem precisa também da janela.
pub fn events(cx: &App) -> Events {
    cx.global::<Services>().hub.listen()
}

/// Entrega os eventos à tela enquanto ela existir. Os que chegam juntos (o texto de uma resposta) viram um desenho só.
pub fn listen<T: 'static>(cx: &mut Context<T>, mut on: impl FnMut(&mut T, Event, &mut Context<T>) + 'static) {
    let mut events = cx.global::<Services>().hub.listen();
    cx.spawn(async move |this, cx| {
        while let Some(event) = events.recv().await {
            let open = this.update(cx, |this, cx| {
                on(this, event, cx);
                while let Ok(event) = events.try_recv() {
                    on(this, event, cx);
                }
            });
            if open.is_err() {
                break;
            }
        }
    })
    .detach();
}

/// O pedido cru, para a tela que precisa saber também do erro.
pub fn request<R: Request>(request: R, cx: &App) -> impl Future<Output = anyhow::Result<R::Reply>> + use<R> {
    cx.global::<Services>().hub.ask(request)
}
