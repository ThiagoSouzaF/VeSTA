//! OpenCode pelo servidor HTTP local dele.

use serde_json::{Map, Value, json};
use vesta_contract::ai::Mode;

use crate::session::Turn;

pub(super) fn args() -> Vec<String> {
    ["serve", "--hostname", "127.0.0.1"].map(String::from).to_vec()
}

pub(crate) fn env(turn: &Turn) -> Option<(String, String)> {
    let mut permission = match turn.mode {
        Mode::Read => json!({ "edit": "deny", "bash": "deny", "webfetch": "allow", "question": "deny" }),
        Mode::Ask => json!({ "edit": "ask", "bash": "ask", "webfetch": "ask", "external_directory": "ask",
            "question": "deny" }),
        Mode::Edit => json!({ "edit": "allow", "bash": "allow", "webfetch": "allow", "question": "deny" }),
    };
    // Os anexos ficam fora do projeto: o agente lê exatamente essas pastas sem perguntar.
    let dirs: Vec<_> = turn.read_dirs.iter().filter(|d| d.exists()).collect();
    if !dirs.is_empty() {
        let mut external = Map::new();
        external.insert("*".into(), "ask".into());
        for dir in dirs {
            external.insert(format!("{}/*", dir.to_string_lossy().replace('\\', "/")), "allow".into());
        }
        permission["external_directory"] = Value::Object(external);
    }
    Some(("OPENCODE_PERMISSION".into(), permission.to_string()))
}

pub(super) fn model(turn: &Turn) -> Option<Value> {
    let (provider, model) = turn.model.split_once('/').filter(|(p, _)| !p.is_empty())?;
    Some(json!({ "providerID": provider, "modelID": model }))
}

pub(super) fn agent(turn: &Turn) -> String {
    match turn.mode {
        Mode::Read => "plan".into(),
        _ if turn.agent.is_empty() => "build".into(),
        _ => turn.agent.clone(),
    }
}
