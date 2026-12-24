//! A tradução dos tipos para o formato que o app do celular lê. Só sai daqui o que está escrito aqui: nada de
//! caminhos, sessões das IAs, campos extras ou hashes.

use serde_json::{Value, json};
use vesta_contract::{
    ai::Connection,
    attachments::Attachment,
    chat::{Activity, ChatHead, Message, Permission, Subagent},
};

use crate::refusal::clean;

/// Conversas de outras telas e do trabalho do próprio app nunca vão para o celular.
pub fn visible(chat: &ChatHead) -> bool {
    // As das quests vão: a tela da quest abre o chat de cada etapa (a lista de conversas as esconde pelo `questId`).
    let others = ["agentId", "teamId", "refine", "hidden", "confine"];
    let internal = ["skillDraft", "memoryConsolidation", "refineRun"];
    let set = |key: &&str| chat.extra.get(*key).is_some_and(|v| !v.is_null() && v != false);
    !others.iter().chain(&internal).any(set)
}

pub fn attachment(a: &Attachment) -> Value {
    json!({
        "id": a.id, "name": a.name, "kind": a.kind, "mime": a.mime, "size": a.size,
        "thumb": a.thumb, "width": a.width, "height": a.height,
    })
}

pub fn activity(activity: &Activity) -> Value {
    let mut activity = activity.clone();
    activity.extra.clear();
    json!(activity)
}

pub fn subagent(subagent: &Subagent) -> Value {
    let mut subagent = subagent.clone();
    subagent.extra.clear();
    subagent.steps.iter_mut().for_each(|s| s.extra.clear());
    json!(subagent)
}

/// `permissions`: o serviço de chat não as grava na mensagem, quem as guarda é o controle remoto.
pub fn message(message: &Message, permissions: &[&Permission]) -> Value {
    let attachments = message.attachments();
    let mut clean_copy = message.clone();
    clean_copy.extra.clear();
    clean_copy.activities.clear();
    clean_copy.subagents.clear();
    clean_copy.error = message.error.as_deref().map(clean);
    let mut out = json!(clean_copy);
    out["activities"] = message.activities.iter().map(activity).collect();
    out["subagents"] = message.subagents.iter().map(subagent).collect();
    if !permissions.is_empty() {
        out["permissions"] = json!(permissions);
    }
    if !attachments.is_empty() {
        out["attachments"] = attachments.iter().map(attachment).collect();
    }
    out
}

pub fn chat(chat: &ChatHead, messages: Vec<Value>) -> Value {
    json!({
        "id": chat.id, "title": chat.title, "provider": chat.provider, "model": chat.model, "mode": chat.mode,
        "projectId": chat.project_id, "questId": chat.extra.get("questId"), "createdAt": chat.created_at, "updatedAt": chat.updated_at,
        // Saber quantas ficaram para trás exigiria ler a conversa inteira.
        "hiddenMessages": 0, "messages": messages,
    })
}

pub fn integrations(list: &[Connection]) -> Value {
    let one = |c: &Connection| {
        let id = c.provider.id();
        let models: Vec<&String> = c.models.iter().take(200).collect();
        let info = json!({
            "id": id, "installed": c.exe.is_some(), "version": c.version,
            "authenticated": c.signed_in, "models": models,
        });
        (id.to_owned(), info)
    };
    Value::Object(list.iter().map(one).collect())
}
