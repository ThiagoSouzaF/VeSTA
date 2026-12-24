//! Eventos stream-json do Claude Code.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};
use vesta_contract::{chat::TaskStatus, usage::Tokens};

use super::{ActivityPatch, Core, Event, SubagentPatch, display::*};
use crate::{limits::claude_windows, session::BackgroundTask};

#[derive(Default)]
pub(super) struct State {
    /// tool_use anunciados como atividade, os que viraram tarefa em segundo plano e task_id -> tool_use.
    tools: HashSet<String>,
    background_tools: HashSet<String>,
    task_tool: HashMap<String, String>,
    /// Custo já informado pelo processo (total_cost_usd soma todos os turnos dele).
    cost_so_far: f64,
}

fn blocks(event: &Value) -> impl Iterator<Item = &Value> {
    event["message"]["content"].as_array().into_iter().flatten()
}

fn non_empty(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

fn task_stats(usage: &Value) -> Map<String, Value> {
    let mut stats = Map::new();
    if usage.is_object() {
        for (to, from) in
            [("toolUses", "tool_uses"), ("tokens", "total_tokens"), ("durationMs", "duration_ms")]
        {
            stats.insert(to.into(), int(&usage[from]).into());
        }
    }
    stats
}

impl State {
    pub fn accept(&mut self, core: &mut Core, event: &Value) {
        if let Some(id) = event["session_id"].as_str().filter(|s| !s.is_empty()) {
            core.out.push(Event::Session(id.into()));
        }
        // O que vem de dentro de um subagente vira etapa do cartão dele, nunca texto da resposta.
        if let Some(parent) = event["parent_tool_use_id"].as_str().filter(|s| !s.is_empty()) {
            return self.step(core, parent, event);
        }
        let kind = str_of(&event["type"]);
        let inner = &event["event"];
        if kind == "stream_event"
            && inner["type"] == "content_block_delta"
            && inner["delta"]["type"] == "text_delta"
        {
            if core.gap && !core.text.ends_with(char::is_whitespace) {
                core.append("\n\n");
            }
            core.gap = false;
            core.append(str_of(&inner["delta"]["text"]));
        }
        match kind {
            "assistant" => self.assistant(core, event),
            "user" => self.tool_results(core, event),
            "system" => {
                self.track_background(core, event);
                self.task(core, event);
            }
            // Um segundo turno começa outra mensagem: os parágrafos ficam separados.
            "stream_event" if inner["type"] == "message_start" && !core.text.is_empty() => core.gap = true,
            "rate_limit_event" => {
                let windows = claude_windows(&event["rate_limit_info"]);
                if !windows.is_empty() {
                    core.out.push(Event::RateLimit { windows, plan: None });
                }
            }
            "result" => self.result(core, event),
            _ => {}
        }
    }

    fn step(&mut self, core: &mut Core, parent: &str, event: &Value) {
        if !core.subs.contains(parent) {
            return;
        }
        let step = |core: &mut Core, step| {
            core.subagent(SubagentPatch { id: parent.into(), step: Some(step), ..Default::default() })
        };
        if event["type"] == "assistant" {
            for block in blocks(event) {
                if block["type"] == "tool_use" {
                    let id = str_of(&block["id"]);
                    core.tool_owner.insert(id.into(), parent.into());
                    let (name, input) = (str_of(&block["name"]), &block["input"]);
                    let (detail, description) = (detail_of(input), str_of(&input["description"]));
                    let title =
                        (!description.is_empty() && description != detail).then(|| clip(description, 160));
                    step(
                        core,
                        ActivityPatch {
                            id: Some(id.into()),
                            kind: Some(tool_kind(name).into()),
                            label: Some(tool_label(name)),
                            detail: Some(clip(detail, 300)),
                            title,
                            status: Some(TaskStatus::Running),
                            ..Default::default()
                        },
                    );
                }
                let text = str_of(&block["text"]).trim();
                if block["type"] == "text" && !text.is_empty() {
                    step(
                        core,
                        ActivityPatch {
                            id: Some(format!("{}:text", str_of(&event["message"]["id"]))),
                            kind: Some("text".into()),
                            label: Some("Escrevendo".into()),
                            detail: Some(clip(text, 300)),
                            status: Some(TaskStatus::Done),
                            ..Default::default()
                        },
                    );
                }
            }
        }
        if event["type"] == "user" {
            for block in blocks(event).filter(|b| b["type"] == "tool_result") {
                let failed = block["is_error"] == true;
                step(
                    core,
                    ActivityPatch {
                        id: Some(str_of(&block["tool_use_id"]).into()),
                        status: Some(if failed { TaskStatus::Error } else { TaskStatus::Done }),
                        result: Some(clip(&text_of(&block["content"]), 400)),
                        ..Default::default()
                    },
                );
            }
        }
    }

    fn assistant(&mut self, core: &mut Core, event: &Value) {
        for block in blocks(event) {
            if block["type"] == "text" && core.text.is_empty() {
                core.append(str_of(&block["text"]));
            }
            if block["type"] != "tool_use" {
                continue;
            }
            let (id, name, input) = (str_of(&block["id"]), str_of(&block["name"]), &block["input"]);
            if name == "Agent" || name == "Task" {
                if !core.subs.contains(id) {
                    core.start_sub(id, input, TaskStatus::Running, None);
                }
                continue;
            }
            let (detail, description) = (detail_of(input), str_of(&input["description"]));
            let background = input["run_in_background"] == true;
            self.tools.insert(id.into());
            if background || name == "Monitor" {
                self.background_tools.insert(id.into());
            }
            core.activity(ActivityPatch {
                id: Some(id.into()),
                kind: Some(tool_kind(name).into()),
                label: Some(tool_label(name)),
                detail: Some(detail.into()),
                title: (!description.is_empty() && description != detail).then(|| clip(description, 160)),
                status: Some(TaskStatus::Running),
                background,
                ..Default::default()
            });
        }
    }

    fn tool_results(&mut self, core: &mut Core, event: &Value) {
        for block in blocks(event).filter(|b| b["type"] == "tool_result") {
            let id = str_of(&block["tool_use_id"]);
            let failed = block["is_error"] == true;
            let status = Some(if failed { TaskStatus::Error } else { TaskStatus::Done });
            if self.tools.contains(id) {
                // Uma ferramenta em segundo plano só confirma aqui; task_updated/task_notification é que a encerra.
                let task = first(&event["tool_use_result"], &["backgroundTaskId", "taskId"]);
                let mut patch = ActivityPatch { id: Some(id.into()), ..Default::default() };
                if !failed && (!task.is_empty() || self.background_tools.contains(id)) {
                    self.background_tools.insert(id.into());
                    if !task.is_empty() {
                        self.task_tool.insert(task.into(), id.into());
                    }
                    patch.background = true;
                    patch.task_id = non_empty(task.into());
                } else {
                    patch.status = status;
                    patch.result = Some(clip(&text_of(&block["content"]), 600));
                }
                core.activity(patch);
            }
            if core.subs.contains(id) {
                let body = text_of(&block["content"]);
                let launched = body
                    .trim_start()
                    .get(..20)
                    .is_some_and(|s| s.eq_ignore_ascii_case("async agent launched"));
                let mut patch = SubagentPatch { id: id.into(), ..Default::default() };
                if !failed && launched {
                    core.background.insert(id.into());
                    patch.background = true;
                } else {
                    patch.status = status;
                    patch.result = Some(summarize(&block["content"]));
                }
                core.subagent(patch);
            }
        }
    }

    fn track_background(&mut self, core: &mut Core, event: &Value) {
        let task = |t: &Value| {
            let task = BackgroundTask {
                task_id: str_of(&t["task_id"]).into(),
                label: clip(str_of(&t["description"]), 160),
            };
            (str_of(&t["task_type"]).to_string(), task)
        };
        let id = str_of(&event["task_id"]);
        let subtype = str_of(&event["subtype"]);
        let ended = subtype == "task_notification"
            || subtype == "task_updated"
                && task_status(str_of(&event["patch"]["status"])) != TaskStatus::Running;
        if subtype == "background_tasks_changed" {
            let list = event["tasks"].as_array().into_iter().flatten();
            core.tasks = list.map(task).filter(|(_, t)| !t.task_id.is_empty()).collect();
            core.out.push(Event::Tasks(core.follow_tasks()));
        } else if subtype == "task_started" && event["is_backgrounded"] == true && !id.is_empty() {
            core.tasks.retain(|(_, t)| t.task_id != id);
            core.tasks.push(task(event));
        } else if ended && !id.is_empty() {
            core.tasks.retain(|(_, t)| t.task_id != id);
        }
    }

    /// Eventos `system` de tarefa: subagentes e comandos em segundo plano ligam task_id ao tool_use_id.
    fn task(&mut self, core: &mut Core, event: &Value) {
        let task_id = str_of(&event["task_id"]);
        let id = match str_of(&event["tool_use_id"]) {
            "" => self.task_tool.get(task_id).cloned().unwrap_or_default(),
            id => id.into(),
        };
        if id.is_empty() {
            return;
        }
        let subtype = str_of(&event["subtype"]);
        if subtype == "task_started" {
            return self.task_started(core, &id, event);
        }
        let sub = core.subs.contains(&id);
        if subtype == "task_progress" && sub {
            let mut stats = task_stats(&event["usage"]);
            if let Some(tool) = event["last_tool_name"].as_str() {
                stats.insert("lastTool".into(), tool.into());
            }
            core.subagent(SubagentPatch { id: id.clone(), stats: Some(stats.into()), ..Default::default() });
        }
        if subtype == "task_updated" {
            let status = task_status(str_of(&event["patch"]["status"]));
            if status == TaskStatus::Running {
                return;
            }
            let ended_at = Some(num(&event["patch"]["end_time"]) as i64).filter(|t| *t != 0);
            if sub {
                core.subagent(SubagentPatch { id, status: Some(status), ended_at, ..Default::default() });
            } else if self.tools.contains(&id) {
                core.activity(ActivityPatch {
                    id: Some(id),
                    status: Some(status),
                    ended_at,
                    ..Default::default()
                });
            }
        } else if subtype == "task_notification" {
            let status = match task_status(str_of(&event["status"])) {
                TaskStatus::Running => TaskStatus::Error,
                status => status,
            };
            let result = non_empty(clip(str_of(&event["summary"]), 4000));
            if sub {
                core.background.remove(&id);
                let stats = Some(task_stats(&event["usage"])).filter(|s| !s.is_empty()).map(Value::from);
                core.subagent(SubagentPatch {
                    id,
                    status: Some(status),
                    result,
                    stats,
                    ..Default::default()
                });
            } else if self.tools.contains(&id) {
                core.activity(ActivityPatch {
                    id: Some(id),
                    status: Some(status),
                    result,
                    ..Default::default()
                });
            }
        }
    }

    fn task_started(&mut self, core: &mut Core, id: &str, event: &Value) {
        let task_id = str_of(&event["task_id"]);
        self.task_tool.insert(task_id.into(), id.into());
        let description = str_of(&event["description"]);
        let background = event["is_backgrounded"] == true;
        let task_id = non_empty(task_id.into());
        if event["task_type"] == "local_agent" || core.subs.contains(id) {
            if !core.subs.contains(id) {
                core.start_sub(id, event, TaskStatus::Running, None);
            }
            if background {
                core.background.insert(id.into());
            }
            core.subagent(SubagentPatch { id: id.into(), task_id, background, ..Default::default() });
            return;
        }
        self.background_tools.insert(id.into());
        if self.tools.insert(id.into()) {
            core.activity(ActivityPatch {
                id: Some(id.into()),
                kind: Some("command".into()),
                label: Some("Segundo plano".into()),
                detail: Some(description.into()),
                status: Some(TaskStatus::Running),
                ..Default::default()
            });
        }
        core.activity(ActivityPatch {
            id: Some(id.into()),
            background: true,
            task_id,
            status: Some(TaskStatus::Running),
            title: non_empty(clip(description, 160)),
            ..Default::default()
        });
    }

    fn result(&mut self, core: &mut Core, event: &Value) {
        let result = str_of(&event["result"]);
        let failed = event["is_error"] == true;
        // Ao retomar, uma tarefa que morreu com o processo anterior entrega antes um turno vazio: nada a contar.
        if event["num_turns"] == 0 && result.is_empty() && !failed {
            return;
        }
        if core.text.is_empty() {
            core.append(result);
        }
        let usage = &event["usage"];
        let total = num(&event["total_cost_usd"]);
        if usage.is_object() || !event["total_cost_usd"].is_null() {
            core.out.push(Event::Cost(Tokens {
                input_tokens: int(&usage["input_tokens"]),
                output_tokens: int(&usage["output_tokens"]),
                cache_tokens: int(&usage["cache_read_input_tokens"])
                    + int(&usage["cache_creation_input_tokens"]),
                cost_usd: (total - self.cost_so_far).max(0.0),
            }));
        }
        self.cost_so_far = self.cost_so_far.max(total);
        if failed {
            let errors =
                event["errors"].as_array().into_iter().flatten().map(str_of).collect::<Vec<_>>().join("\n");
            let message = [errors.as_str(), result, "Falha no Claude"].into_iter().find(|s| !s.is_empty());
            core.out.push(Event::Error(message.unwrap_or_default().into()));
        }
    }
}
