//! Como o VeSTA se apresenta ao AI Memory: produtor, nomes das IAs, escopo e chaves estáveis dos eventos.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use vesta_contract::ai::Provider;

pub use vesta_contract::memory::PRODUCER;

pub fn scope(project: Option<&str>) -> Value {
    json!({ "workspace": "vesta", "project": project.filter(|p| !p.is_empty()).unwrap_or("inbox") })
}

/// O nome que o servidor grava para cada IA.
pub fn agent_name(provider: Provider) -> &'static str {
    match provider {
        Provider::Claude => "claude-code",
        other => other.id(),
    }
}

/// Um evento de `POST /hook/batch`.
pub struct HookEvent<'a> {
    pub event: &'a str,
    pub provider: Provider,
    pub project: Option<&'a str>,
    pub payload: Value,
    /// Identidade estável do evento dentro da sessão: repetir o envio não duplica nada.
    pub event_id: String,
}

fn ingest_key(agent: &str, session: &str, event: &str, event_id: &str) -> String {
    // A mesma serialização do app antigo, para um reenvio entre versões ser reconhecido.
    let identity =
        json!(["external-capture-v1", PRODUCER, "vesta", agent, session, event, event_id]).to_string();
    Sha256::digest(identity.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `{ url, body }` com a procedência e a chave na query.
pub fn batch_item(item: &HookEvent) -> Value {
    let name = if item.event == "user-prompt" { "user-prompt-submit" } else { item.event };
    let agent = agent_name(item.provider);
    let session = item.payload["session_id"].as_str().unwrap_or_default();
    let scope = scope(item.project);
    let mut query = vec![
        ("event", name),
        ("agent", agent),
        ("workspace", "vesta"),
        ("project", scope["project"].as_str().unwrap_or("inbox")),
        ("cwd", item.payload["cwd"].as_str().unwrap_or_default()),
        ("extension", PRODUCER),
        ("source_event", name),
    ];
    let key = ingest_key(agent, session, name, &item.event_id);
    if !session.is_empty() {
        query.push(("ingest_key", &key));
    }
    let mut url = reqwest::Url::parse("http://x/hook").expect("URL fixa");
    url.query_pairs_mut().extend_pairs(query);
    json!({ "url": format!("/hook?{}", url.query().unwrap_or_default()), "body": item.payload })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(text: &str, id: &str) -> reqwest::Url {
        let item = batch_item(&HookEvent {
            event: "user-prompt",
            provider: Provider::OpenCode,
            project: Some("p1"),
            payload: json!({ "session_id": "s-1", "cwd": "C:/x", "prompt": text }),
            event_id: id.into(),
        });
        reqwest::Url::parse(&format!("http://x{}", item["url"].as_str().unwrap())).unwrap()
    }

    fn get(url: &reqwest::Url, name: &str) -> String {
        url.query_pairs().find(|(k, _)| k == name).unwrap().1.into_owned()
    }

    #[test]
    fn events_are_canonical_and_keyed_by_identity_not_content() {
        let first = item("oi", "3");
        assert_eq!(get(&first, "event"), "user-prompt-submit");
        assert_eq!(get(&first, "agent"), "opencode");
        assert_eq!((get(&first, "workspace"), get(&first, "project")), ("vesta".into(), "p1".into()));
        assert_eq!(get(&first, "extension"), PRODUCER);
        assert_eq!(get(&first, "ingest_key").len(), 64);
        assert_eq!(get(&item("OUTRO", "3"), "ingest_key"), get(&first, "ingest_key"));
        assert_ne!(get(&item("oi", "4"), "ingest_key"), get(&first, "ingest_key"));
        assert_eq!(agent_name(Provider::Claude), "claude-code");
        assert_eq!(scope(None)["project"], "inbox");
    }
}
