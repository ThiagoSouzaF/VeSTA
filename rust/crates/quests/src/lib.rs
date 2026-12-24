//! Quests: um objetivo que várias IAs cumprem em etapas, cada uma no seu chat. O plano vem de uma IA ou da pessoa; o
//! chat da própria quest acompanha tudo. Veja `vesta_contract::quests`.

mod brief;
mod edit;
mod engine;
mod flow;
mod model;
mod ops;
mod plan;

use std::sync::Arc;

use anyhow::Result;
use vesta_contract::{Event, quests::*};
use vesta_hub::Hub;
use vesta_store::Store;

use crate::engine::Engine;

/// Monte depois do serviço de chat: assim, ao fechar, as quests param de ouvir antes de os turnos serem interrompidos.
pub fn mount(hub: &Hub, store: &Store) -> Result<()> {
    let engine = Arc::new(Engine::new(hub.clone(), store.clone()));
    engine.recover()?;

    let mut events = hub.listen();
    let listener = engine.clone();
    let task = hub.spawn(async move {
        while let Some(event) = events.recv().await {
            if let Event::TurnEnded { chat, status } = event
                && let Err(e) = listener.turn_ended(&chat, status).await
            {
                eprintln!("Quest não atualizada depois de um turno: {e:#}");
            }
        }
    });
    hub.on_stop(move || async move { task.abort() });

    macro_rules! serve {
        ($request:ty, $handler:path) => {{
            let engine = engine.clone();
            hub.serve(move |request: $request| {
                let engine = engine.clone();
                async move { $handler(&engine, request).await }
            });
        }};
    }
    serve!(CreateQuest, ops::create);
    serve!(UpdateQuest, ops::update);
    serve!(Replan, ops::replan);
    serve!(StartQuest, ops::start);
    serve!(PauseQuest, ops::pause);
    serve!(ResumeQuest, ops::resume);
    serve!(CancelQuest, ops::cancel);
    serve!(DeleteQuest, ops::delete);
    serve!(RetryStep, ops::retry);
    serve!(SkipStep, ops::skip);
    serve!(UpdateStep, ops::update_step);
    serve!(AddStep, ops::add_step);
    serve!(RemoveStep, ops::remove_step);
    serve!(LogQuest, ops::log);
    serve!(QuestChat, ops::chat);

    let e = engine.clone();
    hub.serve(move |_: Quests| {
        let e = e.clone();
        async move { e.all() }
    });
    let e = engine.clone();
    hub.serve(move |GetQuest(id)| {
        let e = e.clone();
        async move { e.get(&id) }
    });
    hub.serve(move |request: QuestBrief| {
        let engine = engine.clone();
        async move { ops::brief(&engine, request) }
    });
    Ok(())
}
