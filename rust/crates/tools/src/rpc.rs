//! As mensagens JSON-RPC do MCP que o VeSTA atende: `initialize`, `ping`, `tools/list` e `tools/call`.

use serde_json::{Map, Value, json};
use vesta_contract::{chat::ChatHead, redact::redact};
use vesta_hub::Hub;

use crate::tool::Kind;

const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

/// `None` para notificações (e respostas do cliente), que não pedem nada de volta.
pub async fn answer(hub: &Hub, kind: Kind, chat: &ChatHead, message: &Value) -> Option<Value> {
    let id = message.get("id")?;
    let method = message.get("method")?.as_str()?;
    let params = &message["params"];
    let result = match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or_default();
            let version = if VERSIONS.contains(&asked) { asked } else { VERSIONS[0] };
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": kind.name(), "version": "1.0.0" },
            })
        }
        "ping" => json!({}),
        "tools/list" => {
            json!({ "tools": kind.tools(chat).iter().map(|t| t.describe()).collect::<Vec<_>>() })
        }
        "tools/call" => call(hub, kind, chat, params).await,
        _ => {
            let error = json!({ "code": -32601, "message": "Método não suportado" });
            return Some(json!({ "jsonrpc": "2.0", "id": id, "error": error }));
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

async fn call(hub: &Hub, kind: Kind, chat: &ChatHead, params: &Value) -> Value {
    let name = params["name"].as_str().unwrap_or_default();
    let done = match kind.tools(chat).into_iter().find(|t| t.name == name) {
        Some(tool) => {
            // Só os argumentos declarados passam: nada que a IA mande troca o que o token fixou.
            let mut args: Map<String, Value> = params["arguments"].as_object().cloned().unwrap_or_default();
            args.retain(|key, _| tool.schema["properties"].get(key).is_some());
            kind.call(hub, chat, name, Value::Object(args)).await
        }
        None => Err(anyhow::anyhow!("Ferramenta indisponível: {name}")),
    };
    match done {
        Ok(result) => json!({ "content": [{ "type": "text", "text": result.to_string() }] }),
        Err(error) => {
            let text = redact(&format!("{error:#}"));
            json!({ "isError": true, "content": [{ "type": "text", "text": text }] })
        }
    }
}
