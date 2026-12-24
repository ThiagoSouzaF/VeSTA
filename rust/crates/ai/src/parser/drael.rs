//! O stream do Drael (text / tool / result / end).

use std::collections::{HashMap, VecDeque};

use serde_json::Value;
use vesta_contract::{chat::TaskStatus, usage::Tokens};

use super::{ActivityPatch, Core, Event, SubagentPatch, display::*};

/// O Drael não dá id às ferramentas: cada resultado fecha a chamada mais antiga de mesmo nome.
#[derive(Default)]
pub(super) struct State {
    calls: u32,
    open: HashMap<String, VecDeque<String>>,
}

impl State {
    fn next_id(&mut self) -> String {
        self.calls += 1;
        format!("drael-{}", self.calls)
    }

    pub fn accept(&mut self, core: &mut Core, event: &Value) {
        let name = str_of(&event["name"]);
        match str_of(&event["type"]) {
            "text" => core.append(str_of(&event["text"])),
            "tool" => {
                let id = self.next_id();
                self.open.entry(name.into()).or_default().push_back(id.clone());
                if name == "task" {
                    return core.start_sub(&id, &event["args"], TaskStatus::Running, None);
                }
                let args = &event["args"];
                core.activity(ActivityPatch {
                    id: Some(id),
                    kind: Some(tool_kind(name).into()),
                    label: Some(name.into()),
                    detail: Some(if args.is_object() { args.to_string() } else { "{}".into() }),
                    status: Some(TaskStatus::Running),
                    ..Default::default()
                });
            }
            "result" => {
                let id = self.open.get_mut(name).and_then(VecDeque::pop_front);
                let id = id.unwrap_or_else(|| self.next_id());
                let failed = !matches!(event["error"], Value::Null | Value::Bool(false));
                let status = Some(if failed { TaskStatus::Error } else { TaskStatus::Done });
                let text = str_of(&event["text"]);
                if name == "task" {
                    let result = Some(clip(text, 12000));
                    core.subagent(SubagentPatch { id, status, result, ..Default::default() });
                } else {
                    core.activity(ActivityPatch {
                        id: Some(id),
                        kind: Some(tool_kind(name).into()),
                        status,
                        result: Some(clip(text, 600)),
                        ..Default::default()
                    });
                }
            }
            "end" => end(core, event),
            _ => {}
        }
    }
}

fn end(core: &mut Core, event: &Value) {
    // A entrada do Drael já conta o cache; `cached` é a parte lida dele.
    let usage = &event["usage"];
    let cached = int(&usage["cached"]);
    core.out.push(Event::Cost(Tokens {
        input_tokens: int(&usage["input"]).saturating_sub(cached),
        output_tokens: int(&usage["output"]),
        cache_tokens: cached,
        cost_usd: 0.0,
    }));
    let refused = str_of(&event["refused"]);
    if !refused.is_empty() || event["refused"] == true || event["stopped"] == "max_turns" {
        let message =
            if refused.is_empty() { "Drael atingiu o limite de etapas desta resposta." } else { refused };
        core.out.push(Event::Error(message.into()));
    }
}
