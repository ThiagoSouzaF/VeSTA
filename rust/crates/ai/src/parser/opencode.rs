//! Eventos do OpenCode (os formatos de `opencode run --format json`).

use std::collections::HashSet;

use serde_json::Value;
use vesta_contract::{chat::TaskStatus, usage::Tokens};

use super::{ActivityPatch, Core, Event, display::*};

#[derive(Default)]
pub(super) struct State {
    seen: HashSet<String>,
}

impl State {
    pub fn accept(&mut self, core: &mut Core, event: &Value) {
        let part = &event["part"];
        let session = match str_of(&event["sessionID"]) {
            "" => str_of(&part["sessionID"]),
            id => id,
        };
        if !session.is_empty() {
            core.out.push(Event::Session(session.into()));
        }
        match str_of(&event["type"]) {
            "text" => {
                let key = str_of(&part["id"]);
                if key.is_empty() || self.seen.insert(key.into()) {
                    let text = match str_of(&part["text"]) {
                        "" => str_of(&event["text"]),
                        text => text,
                    };
                    let gap = if core.text.is_empty() { "" } else { "\n\n" };
                    core.append(&format!("{gap}{text}"));
                }
            }
            "tool_use" => tool(core, part),
            "step_finish" if part.is_object() => {
                let t = &part["tokens"];
                core.out.push(Event::Cost(Tokens {
                    input_tokens: int(&t["input"]),
                    output_tokens: int(&t["output"]) + int(&t["reasoning"]),
                    cache_tokens: int(&t["cache"]["read"]) + int(&t["cache"]["write"]),
                    cost_usd: num(&part["cost"]),
                }));
            }
            "error" => {
                let error = &event["error"];
                let messages =
                    [str_of(&error["data"]["message"]), str_of(&error["message"]), "Falha no OpenCode"];
                let message = messages.into_iter().find(|s| !s.is_empty()).unwrap_or_default();
                core.out.push(Event::Error(message.into()));
            }
            _ => {}
        }
    }
}

fn tool(core: &mut Core, part: &Value) {
    let state = &part["state"];
    let input = &state["input"];
    let id = first(part, &["callID", "id"]);
    let name = str_of(&part["tool"]);
    let status = match str_of(&state["status"]) {
        "error" => TaskStatus::Error,
        "completed" => TaskStatus::Done,
        _ => TaskStatus::Running,
    };
    let finished = status != TaskStatus::Running;
    let output = ["output", "error"].into_iter().map(|k| &state[k]).find(|v| !text_of(v).is_empty());
    if name == "task" {
        let result = finished.then(|| summarize(output.unwrap_or(&state["title"])));
        core.start_sub(id, input, status, result);
        return;
    }
    let detail = match str_of(&state["title"]) {
        "" => first(input, &["query", "path", "command", "filePath", "pattern"]),
        title => title,
    };
    core.activity(ActivityPatch {
        id: (!id.is_empty()).then(|| id.into()),
        kind: Some(tool_kind(name).into()),
        label: Some(tool_label(name)),
        detail: Some(detail.into()),
        status: Some(status),
        result: finished.then(|| clip(&output.map(text_of).unwrap_or_default(), 600)),
        ..Default::default()
    });
}
