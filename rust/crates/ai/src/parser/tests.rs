use serde_json::{Value, json};
use vesta_contract::{
    ai::Provider,
    chat::{Activity, Subagent, TaskStatus},
};

use super::*;
use crate::merge::Merger;

/// O parser e a mesma mesclagem que o driver usa.
struct Player {
    parser: Parser,
    merger: Merger,
    clock: i64,
    activities: Vec<Activity>,
    subagents: Vec<Subagent>,
    events: Vec<Event>,
}

impl Player {
    fn new(provider: Provider) -> Self {
        let parser = Parser::new(provider);
        let merger = Merger::default();
        Self {
            parser,
            merger,
            clock: 1000,
            activities: Vec::new(),
            subagents: Vec::new(),
            events: Vec::new(),
        }
    }

    fn feed(&mut self, events: &[Value]) {
        for event in events {
            self.clock += 10;
            for out in self.parser.accept(event) {
                match out {
                    Event::Activity(patch) => {
                        let new = self.merger.activity(patch, self.clock);
                        match self.activities.iter_mut().find(|a| a.id == new.id) {
                            Some(old) => *old = new,
                            None => self.activities.push(new),
                        }
                    }
                    Event::Subagent(patch) => {
                        let new = self.merger.subagent(*patch, self.clock);
                        match self.subagents.iter_mut().find(|s| s.tool_use_id == new.tool_use_id) {
                            Some(old) => *old = new,
                            None => self.subagents.push(new),
                        }
                    }
                    other => self.events.push(other),
                }
            }
        }
    }

    fn text(&self) -> &str {
        &self.parser.core.text
    }

    fn cost(&self) -> Option<Tokens> {
        self.events.iter().find_map(|e| if let Event::Cost(t) = e { Some(*t) } else { None })
    }

    fn failed(&self) -> bool {
        self.events.iter().any(|e| matches!(e, Event::Error(_)))
    }
}

fn fixture(text: &str) -> Vec<Value> {
    text.lines().filter(|l| !l.is_empty()).map(|l| serde_json::from_str(l).unwrap()).collect()
}

fn delta(text: &str) -> Value {
    json!({ "type": "stream_event", "event": { "type": "content_block_delta",
        "delta": { "type": "text_delta", "text": text } } })
}

#[test]
fn claude_streams_the_text_once() {
    let mut p = Player::new(Provider::Claude);
    p.feed(&[
        delta("Hello"),
        json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "Hello" }] } }),
        json!({ "type": "result", "result": "Hello" }),
    ]);
    assert_eq!(p.text(), "Hello");
    p.parser.next_turn();
    p.feed(&[delta("dois")]);
    assert_eq!(p.text(), "dois");
}

#[test]
fn claude_real_capture_keeps_background_work_open_until_its_notification() {
    let events = fixture(include_str!("../../tests/fixtures/claude-background-monitor-subagents.jsonl"));
    let ack = events.iter().position(|e| e["tool_use_result"]["backgroundTaskId"].is_string()).unwrap();
    let mut p = Player::new(Provider::Claude);
    p.feed(&events[..=ack]);
    let bash = p.activities.iter().find(|a| a.background).unwrap();
    assert_eq!((bash.status, bash.task_id.as_deref()), (TaskStatus::Running, Some("blmprbzeo")));
    assert_eq!(bash.title.as_deref(), Some("Sleep 20 seconds then echo bgdone"));
    p.feed(&events[ack + 1..]);
    assert!(p.activities.iter().all(|a| a.status == TaskStatus::Done && a.ended_at >= a.started_at));
    assert_eq!(p.activities.iter().filter(|a| a.background).count(), 2);
    assert_eq!(p.subagents.len(), 2);
    for sub in &p.subagents {
        assert_eq!(sub.status, TaskStatus::Done);
        assert!(sub.background && sub.extra["stats"]["toolUses"] == 1 && sub.extra["taskId"].is_string());
        assert!(sub.steps.iter().all(|s| s.status != TaskStatus::Running));
    }
    assert!(p.subagents[0].steps.iter().any(|s| s.kind.as_deref() == Some("command")));
}

#[test]
fn claude_real_capture_runs_parallel_subagents_side_by_side() {
    let events = fixture(include_str!("../../tests/fixtures/claude-subagents-parallel.jsonl"));
    let second = events.iter().enumerate().filter(|(_, e)| e["subtype"] == "task_started").nth(1).unwrap().0;
    let mut p = Player::new(Provider::Claude);
    p.feed(&events[..=second]);
    assert!(p.subagents.iter().all(|s| s.status == TaskStatus::Running));
    assert_eq!(p.subagents.len(), 2);
    p.feed(&events[second + 1..]);
    assert!(p.subagents.iter().all(|s| s.status == TaskStatus::Done && s.ended_at.is_some()));
    assert!(!p.parser.background_running());
}

#[test]
fn claude_stopped_background_command_uses_the_cli_end_time() {
    let mut p = Player::new(Provider::Claude);
    p.feed(&[
        json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "id": "tu1", "name": "Bash",
            "input": { "command": "sleep 300", "run_in_background": true } }] } }),
        json!({ "type": "system", "subtype": "task_started", "task_id": "b1", "tool_use_id": "tu1",
            "is_backgrounded": true, "task_type": "local_bash" }),
        json!({ "type": "system", "subtype": "task_updated", "task_id": "b1",
            "patch": { "status": "killed", "end_time": 5000 } }),
        json!({ "type": "system", "subtype": "task_notification", "task_id": "b1", "tool_use_id": "tu1",
            "status": "stopped", "summary": "parado" }),
    ]);
    let a = &p.activities[0];
    assert_eq!(
        (a.status, a.ended_at, a.result.as_deref()),
        (TaskStatus::Stopped, Some(5000), Some("parado"))
    );
}

#[test]
fn claude_background_task_list_ignores_subagents() {
    let mut p = Player::new(Provider::Claude);
    p.feed(&[json!({ "type": "system", "subtype": "background_tasks_changed", "tasks": [
        { "task_id": "b1", "task_type": "local_bash", "description": "dev server" },
        { "task_id": "a1", "task_type": "local_agent", "description": "revisor" }] })]);
    let tasks = p.parser.core.follow_tasks();
    assert_eq!(tasks, [BackgroundTask { task_id: "b1".into(), label: "dev server".into() }]);
    p.feed(&[
        json!({ "type": "system", "subtype": "task_notification", "task_id": "b1", "status": "completed" }),
    ]);
    assert!(p.parser.core.follow_tasks().is_empty());
}

#[test]
fn claude_cost_counts_only_what_grew_and_permissions_name_the_subagent() {
    let mut p = Player::new(Provider::Claude);
    let result = |total: f64| {
        json!({ "type": "result", "result": "ok", "total_cost_usd": total,
        "usage": { "input_tokens": 1, "cache_read_input_tokens": 2, "cache_creation_input_tokens": 3 } })
    };
    p.feed(&[result(0.5), result(0.75)]);
    let costs: Vec<f64> = p
        .events
        .iter()
        .filter_map(|e| if let Event::Cost(t) = e { Some(t.cost_usd) } else { None })
        .collect();
    assert_eq!(costs, [0.5, 0.25]);
    assert_eq!(p.cost().unwrap().cache_tokens, 5);
    p.feed(&[
        json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "id": "agent1", "name": "Agent",
            "input": { "description": "Criar pasta", "prompt": "mkdir x" } }] } }),
        json!({ "type": "assistant", "parent_tool_use_id": "agent1", "message": { "content": [
            { "type": "tool_use", "id": "bash1", "name": "Bash", "input": { "command": "mkdir x" } }] } }),
    ]);
    assert_eq!(p.parser.owner_of("bash1").as_deref(), Some("Criar pasta"));
    assert_eq!(p.parser.owner_of("outro"), None);
}

#[test]
fn codex_commands_tools_and_a_subagent_thread() {
    let n = |method: &str, params: Value| json!({ "method": method, "params": params });
    let item = |thread: &str, item: Value| json!({ "threadId": thread, "item": item });
    let mut p = Player::new(Provider::Codex);
    p.feed(&[
        n("thread/started", json!({ "thread": { "id": "main" } })),
        n("item/started", item("main", json!({ "type": "agentMessage", "id": "m1", "text": "" }))),
        n("item/agentMessage/delta", json!({ "threadId": "main", "itemId": "m1", "delta": "Olá" })),
        n("item/completed", item("main", json!({ "type": "agentMessage", "id": "m1", "text": "Olá" }))),
        n(
            "item/started",
            item(
                "main",
                json!({ "type": "commandExecution", "id": "c1",
            "command": "\"C:\\x\\powershell.exe\" -Command 'npm test'" }),
            ),
        ),
        n(
            "item/started",
            item(
                "main",
                json!({ "type": "collabAgentToolCall", "id": "sp", "tool": "spawnAgent",
            "prompt": "achar bug", "receiverThreadIds": ["t2"] }),
            ),
        ),
        n(
            "thread/started",
            json!({ "thread": { "id": "t2", "parentThreadId": "main", "agentNickname": "Ada" } }),
        ),
        n("item/started", item("t2", json!({ "type": "commandExecution", "id": "sc1", "command": "ls" }))),
    ]);
    assert_eq!(p.text(), "Olá");
    assert_eq!(p.activities[0].detail.as_deref(), Some("npm test"));
    assert_eq!(p.subagents[0].steps[0].status, TaskStatus::Running);
    assert_eq!(p.parser.owner_of_thread("t2").as_deref(), Some("Ada"));
    assert_eq!(p.parser.owner_of_thread("main"), None);
    p.feed(&[
        n(
            "item/completed",
            item(
                "main",
                json!({ "type": "commandExecution", "id": "c1", "command": "npm test",
            "status": "completed", "aggregatedOutput": "ok 5 tests" }),
            ),
        ),
        n(
            "item/completed",
            item(
                "main",
                json!({ "type": "collabAgentToolCall", "id": "w", "tool": "wait",
            "agentsStates": { "t2": { "status": "completed", "message": "pronto" } } }),
            ),
        ),
        n(
            "thread/tokenUsage/updated",
            json!({ "threadId": "main", "tokenUsage": { "last":
            { "inputTokens": 10, "cachedInputTokens": 4, "outputTokens": 3 } } }),
        ),
        n("turn/completed", json!({ "threadId": "main", "turn": { "status": "completed" } })),
    ]);
    assert_eq!(p.activities[0].result.as_deref(), Some("ok 5 tests"));
    assert_eq!((p.subagents[0].status, p.subagents[0].result.as_str()), (TaskStatus::Done, "pronto"));
    let cost = p.cost().unwrap();
    assert_eq!((cost.input_tokens, cost.cache_tokens, cost.output_tokens), (6, 4, 3));
    assert!(!p.failed());
}

#[test]
fn codex_new_subagent_announcements_and_rate_limits() {
    let mut p = Player::new(Provider::Codex);
    p.parser.core.main_thread = Some("main".into());
    p.feed(&[
        json!({ "method": "item/started", "params": { "threadId": "main", "item": { "type": "subAgentActivity",
            "id": "s1", "kind": "started", "agentThreadId": "sub", "agentPath": "/root/criar_pasta" } } }),
        json!({ "method": "account/rateLimits/updated", "params": { "rateLimits": { "planType": "plus",
            "primary": { "usedPercent": 50, "windowDurationMins": 300 } } } }),
        json!({ "method": "account/rateLimits/updated", "params": { "rateLimits": {} } }),
    ]);
    assert_eq!(p.parser.owner_of_thread("sub").as_deref(), Some("criar pasta"));
    assert_eq!(p.events.len(), 1, "um aviso sem janelas não vira evento");
    assert!(matches!(&p.events[0], Event::RateLimit { plan: Some(plan), .. } if plan == "plus"));
}

#[test]
fn opencode_does_not_repeat_text_and_follows_tool_states() {
    let mut p = Player::new(Provider::OpenCode);
    let text = json!({ "type": "text", "sessionID": "ses_a", "part": { "id": "p1", "text": "Olá" } });
    let tool = |state: Value| json!({ "type": "tool_use", "part": { "callID": "k1", "tool": "bash", "state": state } });
    p.feed(&[text.clone(), text, tool(json!({ "status": "running", "input": { "command": "ls" } }))]);
    assert_eq!(p.text(), "Olá");
    assert!(p.events.iter().any(|e| matches!(e, Event::Session(s) if s == "ses_a")));
    assert_eq!(p.activities[0].status, TaskStatus::Running);
    p.feed(&[
        tool(json!({ "status": "completed", "input": { "command": "ls" }, "output": "a b" })),
        json!({ "type": "tool_use", "part": { "callID": "s1", "tool": "task",
            "state": { "status": "running", "input": { "description": "Revisar", "prompt": "x" } } } }),
    ]);
    assert_eq!(p.activities.len(), 1);
    assert_eq!((p.activities[0].status, p.activities[0].result.as_deref()), (TaskStatus::Done, Some("a b")));
    assert_eq!(p.subagents[0].label, "Revisar");
}

#[test]
fn drael_reports_tool_failures_usage_and_turn_exhaustion() {
    let mut p = Player::new(Provider::Drael);
    p.feed(&[
        json!({ "type": "text", "text": "Hello" }),
        json!({ "type": "tool", "name": "vesta-memory__memory_query", "args": { "query": "x" } }),
        json!({ "type": "result", "name": "vesta-memory__memory_query", "error": true, "text": "failure" }),
        json!({ "type": "end", "stopped": "max_turns", "usage": { "input": 12, "output": 3, "cached": 4 } }),
    ]);
    assert_eq!(p.text(), "Hello");
    let a = &p.activities[0];
    assert_eq!((a.kind.as_deref(), a.status), (Some("memory"), TaskStatus::Error));
    let cost = p.cost().unwrap();
    assert_eq!((cost.input_tokens, cost.cache_tokens, cost.output_tokens), (8, 4, 3));
    assert!(p.failed());
}

#[test]
fn words_from_the_clis_and_tool_names_map_to_ours() {
    use TaskStatus::*;
    let words = ["completed", "failed", "killed", "interrupted", "running", "shutdown", "notFound"];
    let ours = [Done, Error, Stopped, Stopped, Running, Done, Error];
    assert_eq!(words.map(display::task_status), ours);
    let kinds = ["Bash", "Read", "Grep", "WebFetch", "TodoWrite", "mcp__x__y", "Monitor", "Skill"];
    let expected = ["command", "file", "search", "web", "todo", "mcp", "monitor", "tool"];
    assert_eq!(kinds.map(display::tool_kind), expected);
    assert_eq!(display::tool_label("mcp__vesta-memory__memory_query"), "Memória · memory_query");
    assert_eq!(display::tool_label("mcp__vesta-quest__step_done"), "Quest · step_done");
    let framed = json!("[Subagent hand-back] Intro. The report follows:\n\n  linha 1\n  linha 2");
    assert_eq!(display::summarize(&framed), "linha 1\nlinha 2");
}
