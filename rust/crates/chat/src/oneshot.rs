//! Um pedido avulso a uma IA, sem conversa: outros serviços usam para resumir, revisar ou decidir algo.

use std::{path::PathBuf, time::Duration};

use anyhow::{Result, anyhow, bail};
use vesta_ai::{Session, Signal, Turn};
use vesta_contract::{ai::AskAi, usage::RecordCost};
use vesta_hub::Hub;

use crate::Starter;

/// Atende os pedidos avulsos. Não precisa das conversas: o juiz de um sistema usa só isto.
pub fn mount(hub: &Hub, workspace: PathBuf, start: Starter) {
    let work = hub.clone();
    hub.serve(move |request| {
        let (hub, workspace, start) = (work.clone(), workspace.clone(), start.clone());
        async move { ask(&hub, workspace, start, request).await }
    });
}

async fn ask(hub: &Hub, workspace: PathBuf, start: Starter, request: AskAi) -> Result<String> {
    let cwd = request.cwd.map_or(workspace, PathBuf::from);
    std::fs::create_dir_all(&cwd)?;
    let provider = request.provider;
    let turn = Turn {
        provider,
        model: request.model,
        prompt: request.prompt.into(),
        cwd,
        mode: request.mode,
        ..Default::default()
    };
    let Session { mut signals, control } = start(turn)?;
    let answer = async {
        while let Some(signal) = signals.recv().await {
            match signal {
                Signal::Cost(tokens) => {
                    hub.spawn(hub.ask(RecordCost { provider, tokens, turn: true }));
                }
                Signal::TurnEnded { error: Some(error), .. } => return Err(anyhow!(error)),
                Signal::TurnEnded { text, .. } => return Ok(text),
                _ => {}
            }
        }
        bail!("A IA encerrou sem responder")
    };
    let answer = tokio::time::timeout(Duration::from_secs(request.minutes * 60), answer).await;
    if answer.is_err() {
        control.stop();
    }
    answer.unwrap_or_else(|_| bail!("A IA demorou mais de {} minutos para responder", request.minutes))
}
