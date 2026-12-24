//! Codex pelo app-server (JSON-RPC com pedidos de aprovação).

use serde_json::{Value, json};
use vesta_contract::ai::{Effort, Mode};

use crate::session::Turn;

/// O Codex lê a telemetria da configuração dele, então ela é desligada na linha de comando.
pub(crate) const PRIVATE_ARGS: [&str; 2] = ["-c", "analytics.enabled=false"];

pub(super) fn args(turn: &Turn, mcp: Vec<String>) -> Vec<String> {
    let mut args = vec!["app-server".to_string()];
    args.extend(PRIVATE_ARGS.map(String::from));
    if let Some(effort) = turn.effort {
        // O Codex vai até xhigh.
        let effort = if effort == Effort::Max { Effort::Xhigh } else { effort };
        args.extend(["-c".into(), format!("model_reasoning_effort=\"{}\"", effort.id())]);
    }
    args.extend(mcp);
    args
}

pub(super) fn thread(turn: &Turn) -> Value {
    let (approval, sandbox) = match turn.mode {
        Mode::Ask => ("on-request", "read-only"),
        Mode::Edit => ("never", "danger-full-access"),
        Mode::Read => ("never", "read-only"),
    };
    let mut thread = json!({ "approvalPolicy": approval, "sandbox": sandbox });
    if !turn.model.is_empty() {
        thread["model"] = turn.model.clone().into();
    }
    thread
}
