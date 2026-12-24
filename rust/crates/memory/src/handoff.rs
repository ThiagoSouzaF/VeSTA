//! A passagem de contexto entre IAs ou projetos.

use anyhow::Result;
use serde_json::json;
use vesta_contract::{chat::Role, memory::HandoffFrom, redact::redact};

use crate::{
    Memory,
    protocol::scope,
    sessions::{captures, cwd, detach, drain},
    text::{clip, head},
};

/// Deixa na memória uma passagem de contexto para a próxima IA (ou o próximo projeto).
pub async fn leave(memory: &Memory, id: &str, from: HandoffFrom) -> Result<()> {
    if matches!(from, HandoffFrom::Project(_)) {
        detach(memory, id, "project-moved")?;
        if let Err(e) = drain(memory).await {
            memory.fail(&e);
        }
    }
    let chat = memory.store.chat(id)?;
    if !captures(memory, &chat)? {
        return Ok(());
    }
    let messages = memory.store.messages(id, None, 30)?.messages;
    let last = |role: Role, max: usize| {
        let found = messages.iter().rev().find(|m| m.role == role && !m.text.is_empty());
        clip(found.map_or("", |m| &m.text), max)
    };
    let title = clip(&chat.title, 80);
    let (came, next) = match from {
        HandoffFrom::Provider(old) => {
            (format!("passou de {} para {}", old.id(), chat.provider.id()), "de onde a IA anterior parou")
        }
        HandoffFrom::Project(name) => {
            (format!("veio do projeto {}", name.as_deref().unwrap_or("Espaço pessoal")), "neste projeto")
        }
    };
    let summary = format!(
        "A conversa \"{title}\" {came}. Último pedido do usuário: {} Última resposta: {}",
        last(Role::User, 300),
        last(Role::Assistant, 500)
    );
    let mut args = scope(chat.project_id.as_deref());
    args["summary"] = json!(head(&redact(&summary), 1500));
    args["next_steps"] = json!([head(&redact(&format!("Continuar a conversa \"{title}\" {next}.")), 300)]);
    let folder = cwd(memory, chat.project_id.as_deref())?;
    if !folder.is_empty() {
        args["cwd"] = json!(folder);
    }
    memory.client.call("memory_handoff_begin", args).await?;
    Ok(())
}
