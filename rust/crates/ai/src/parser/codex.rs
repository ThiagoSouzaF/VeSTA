//! Notificações JSON-RPC (`{method, params}`) do app-server do Codex.

use std::collections::HashSet;

use serde_json::{Value, json};
use vesta_contract::{chat::TaskStatus, usage::Tokens};

use super::{ActivityPatch, Core, Event, SubagentPatch, display::*};
use crate::{
    limits::codex_windows,
    mcp::{MEMORY_SERVER, QUEST_SERVER},
};

#[derive(Default)]
pub(super) struct State {
    /// Mensagens que vieram em pedaços: o fim delas não repete o texto.
    streamed: HashSet<String>,
    usage: Tokens,
}

/// Um item do Codex como atividade; `None` para os que aparecem de outro jeito.
fn item(it: &Value, done: bool) -> Option<ActivityPatch> {
    let declined = it["status"] == "declined";
    let status = match str_of(&it["status"]) {
        _ if !done => TaskStatus::Running,
        "failed" | "declined" => TaskStatus::Error,
        _ => TaskStatus::Done,
    };
    let pick = |running: &str, ok: &str, no: &str| match (done, declined) {
        (false, _) => running.to_string(),
        (true, false) => ok.to_string(),
        (true, true) => no.to_string(),
    };
    let mut result = None;
    let (label, detail, kind) = match str_of(&it["type"]) {
        "commandExecution" => {
            let output = str_of(&it["aggregatedOutput"]);
            result = (done && !output.is_empty()).then(|| clip(output, 600));
            let label = pick("Executando comando", "Comando concluído", "Comando negado");
            (label, plain_command(str_of(&it["command"])), "command")
        }
        "fileChange" => {
            let changes = it["changes"].as_array().into_iter().flatten();
            let paths = changes.map(|c| str_of(&c["path"])).collect::<Vec<_>>().join(", ");
            (pick("Alterando arquivos", "Arquivos atualizados", "Alteração negada"), paths, "file")
        }
        "mcpToolCall" if it["server"] == QUEST_SERVER => {
            let step = str_of(&it["arguments"]["stepId"]).to_string();
            (format!("Quest · {}", str_of(&it["tool"])), step, "mcp")
        }
        "mcpToolCall" if it["server"] == MEMORY_SERVER => {
            let label = tool_label(&format!("{MEMORY_SERVER}_{}", str_of(&it["tool"])));
            (label, first(&it["arguments"], &["query", "path"]).to_string(), "memory")
        }
        "mcpToolCall" => {
            let parts = [str_of(&it["server"]), str_of(&it["tool"])];
            let detail = parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            ("Consultando ferramenta".into(), detail, "mcp")
        }
        "webSearch" => ("Pesquisando na web".into(), str_of(&it["query"]).to_string(), "web"),
        "dynamicToolCall" => {
            let tool = first(it, &["tool", "name"]);
            let tool = if tool.is_empty() { "ferramenta" } else { tool };
            (format!("Usando {tool}"), String::new(), "tool")
        }
        _ => return None,
    };
    Some(ActivityPatch {
        id: it["id"].as_str().map(Into::into),
        kind: Some(kind.into()),
        label: Some(label),
        detail: Some(detail),
        status: Some(status),
        result,
        ..Default::default()
    })
}

impl State {
    pub fn accept(&mut self, core: &mut Core, event: &Value) {
        let method = str_of(&event["method"]);
        let p = &event["params"];
        let it = &p["item"];
        let thread = match str_of(&p["threadId"]) {
            "" => str_of(&p["thread"]["id"]),
            id => id,
        };
        // Os limites chegam como aviso (atualização parcial) e como resposta da leitura.
        if method.starts_with("account/rateLimits/") {
            let (windows, plan) = codex_windows(p);
            if !windows.is_empty() {
                core.out.push(Event::RateLimit { windows, plan });
            }
            return;
        }
        if method == "thread/started" {
            thread_started(core, &p["thread"]);
        }
        let main = core.main_thread.clone();
        if main.as_deref().is_some_and(|m| !thread.is_empty() && thread != m) {
            return sub_thread(core, method, thread, it);
        }
        match method {
            "item/started" if it["type"] == "agentMessage" => core.paragraph = true,
            "item/agentMessage/delta" => {
                self.streamed.insert(str_of(&p["itemId"]).into());
                if core.paragraph && !core.text.is_empty() {
                    core.append("\n\n");
                }
                core.paragraph = false;
                core.append(str_of(&p["delta"]));
            }
            "item/completed" if it["type"] == "agentMessage" => {
                let text = str_of(&it["text"]);
                if !text.is_empty() && !self.streamed.contains(str_of(&it["id"])) {
                    let gap = if core.text.is_empty() { "" } else { "\n\n" };
                    core.append(&format!("{gap}{text}"));
                    core.paragraph = false;
                }
            }
            "thread/tokenUsage/updated" if main.as_deref() == Some(thread) => {
                self.count(&p["tokenUsage"]["last"])
            }
            "turn/completed" if main.as_deref() == Some(thread) => {
                if self.usage.input_tokens + self.usage.output_tokens > 0 {
                    core.out.push(Event::Cost(self.usage));
                }
                if p["turn"]["status"] == "failed" {
                    fail(core, &p["turn"]["error"], "O Codex não concluiu a resposta");
                }
            }
            "error" if p["willRetry"] != true => fail(core, &p["error"], "Falha no Codex"),
            _ => {}
        }
        if matches!(method, "item/started" | "item/completed") && it.is_object() {
            work_item(core, it, method == "item/completed");
        }
    }

    /// O Codex conta o cache dentro da entrada: o VeSTA guarda a entrada nova e o cache separados.
    fn count(&mut self, last: &Value) {
        let cached = int(&last["cachedInputTokens"]) + int(&last["cacheWriteInputTokens"]);
        self.usage.input_tokens += int(&last["inputTokens"]).saturating_sub(cached);
        self.usage.output_tokens += int(&last["outputTokens"]);
        self.usage.cache_tokens += cached;
    }
}

fn fail(core: &mut Core, error: &Value, fallback: &str) {
    let message = str_of(&error["message"]);
    core.out.push(Event::Error(if message.is_empty() { fallback } else { message }.into()));
}

fn thread_started(core: &mut Core, thread: &Value) {
    let id = str_of(&thread["id"]);
    if core.main_thread.is_none() && !id.is_empty() {
        core.main_thread = Some(id.into());
    }
    if core.main_thread.as_deref() == Some(id) {
        core.out.push(Event::Session(id.into()));
    } else if !str_of(&thread["parentThreadId"]).is_empty() {
        // A conversa do subagente diz o nome dele, até antes de o pedido de criação informar o id.
        let preview = str_of(&thread["preview"]).split('\n').next().unwrap_or("");
        let names = [str_of(&thread["agentNickname"]), str_of(&thread["agentRole"]), preview, "subagente"];
        let name = names.into_iter().find(|s| !s.is_empty()).unwrap_or_default();
        core.thread_label.insert(id.into(), clip(name, 120));
    }
}

/// O trabalho dentro da conversa de um subagente vira etapa do cartão dele.
fn sub_thread(core: &mut Core, method: &str, thread: &str, it: &Value) {
    let Some(owner) = core.thread_owner.get(thread).cloned() else { return };
    if !matches!(method, "item/started" | "item/completed") {
        return;
    }
    if let Some(mut step) = item(it, method == "item/completed") {
        step.detail = step.detail.map(|d| clip(&d, 300));
        core.subagent(SubagentPatch { id: owner, step: Some(step), ..Default::default() });
    }
}

fn close_sub(core: &mut Core, id: String, status: TaskStatus, result: Option<String>) {
    core.subagent(SubagentPatch { id, status: Some(status), result, ..Default::default() });
}

fn work_item(core: &mut Core, it: &Value, done: bool) {
    let agent = str_of(&it["agentThreadId"]);
    if it["type"] == "subAgentActivity" && !agent.is_empty() {
        // O Codex novo anuncia cada subagente pela conversa e pelo caminho ("/root/criar_pasta").
        let path = str_of(&it["agentPath"]).split('/').rfind(|s| !s.is_empty()).unwrap_or("subagente");
        core.thread_owner.insert(agent.into(), agent.into());
        let label = core
            .thread_label
            .entry(agent.into())
            .or_insert_with(|| clip(&path.replace('_', " "), 120))
            .clone();
        let kind = str_of(&it["kind"]);
        if kind == "started" && !core.subs.contains(agent) {
            let input = json!({ "subagent_type": "agent", "description": label });
            core.start_sub(agent, &input, TaskStatus::Running, None);
        }
        if matches!(kind, "completed" | "failed" | "errored" | "interrupted") && core.subs.contains(agent) {
            close_sub(core, agent.into(), task_status(kind), None);
        }
    } else if it["type"] == "collabAgentToolCall" {
        let id = str_of(&it["id"]);
        if it["tool"] == "spawnAgent" {
            for thread in it["receiverThreadIds"].as_array().into_iter().flatten() {
                core.thread_owner.insert(str_of(thread).into(), id.into());
            }
            if !core.subs.contains(id) {
                let prompt = str_of(&it["prompt"]);
                let description = prompt.split('\n').next().unwrap_or("");
                let input = json!({ "subagent_type": "agent", "prompt": prompt, "description": description });
                core.start_sub(id, &input, TaskStatus::Running, None);
            }
        }
        // Toda chamada de colaboração traz o estado dos agentes: os que terminaram fecham o cartão.
        for (thread, state) in it["agentsStates"].as_object().into_iter().flatten() {
            let status = str_of(&state["status"]);
            let over = matches!(status, "completed" | "errored" | "shutdown" | "interrupted" | "notFound");
            if let Some(owner) = core.thread_owner.get(thread).cloned().filter(|_| over) {
                let message = str_of(&state["message"]);
                let result = (!message.is_empty()).then(|| clip(message, 4000));
                close_sub(core, owner, task_status(status), result);
            }
        }
    } else if let Some(patch) = item(it, done) {
        core.activity(patch);
    }
}
