//! Como as ferramentas aparecem na tela (tipo, rótulo, detalhe) e a limpeza do texto de resultado.

use serde_json::Value;
use vesta_contract::chat::TaskStatus;

use crate::mcp::{MEMORY_SERVER, QUEST_SERVER};

pub(crate) fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

pub(crate) fn str_of(value: &Value) -> &str {
    value.as_str().unwrap_or("")
}

/// Número de um JSON que pode vir como texto; o que não é número vale zero.
pub(crate) fn num(value: &Value) -> f64 {
    let n = value.as_f64().or_else(|| value.as_str().and_then(|s| s.parse().ok()));
    n.filter(|n: &f64| n.is_finite()).unwrap_or(0.0)
}

pub(crate) fn int(value: &Value) -> u64 {
    num(value).max(0.0) as u64
}

/// O primeiro dos campos que veio preenchido.
pub(crate) fn first<'a>(input: &'a Value, keys: &[&str]) -> &'a str {
    keys.iter().map(|k| str_of(&input[*k])).find(|s| !s.is_empty()).unwrap_or("")
}

pub(crate) fn detail_of(input: &Value) -> &str {
    first(input, &["command", "file_path", "path", "pattern", "url", "query", "description"])
}

pub(crate) fn tool_kind(name: &str) -> &'static str {
    const PREFIXES: [(&str, &[&str]); 5] = [
        ("command", &["bash", "shell", "powershell", "command", "exec"]),
        ("file", &["read", "write", "edit", "multiedit", "notebookedit", "patch", "apply_patch", "file"]),
        ("search", &["grep", "glob", "list", "ls", "find", "search", "toolsearch"]),
        ("web", &["web", "fetch", "browser"]),
        ("todo", &["todo", "taskcreate", "task_create", "taskupdate", "task_update"]),
    ];
    let name = name.to_lowercase();
    if name.contains(MEMORY_SERVER) || name.contains("vesta_memory") {
        return "memory";
    }
    if name.starts_with("mcp__") || name.starts_with("mcp_") {
        return "mcp";
    }
    match name.as_str() {
        "monitor" => "monitor",
        "run" => "command",
        _ => PREFIXES
            .iter()
            .find(|(_, p)| p.iter().any(|p| name.starts_with(p)))
            .map_or("tool", |(kind, _)| kind),
    }
}

pub(crate) fn tool_label(name: &str) -> String {
    if let Some(i) = name.find(&format!("{QUEST_SERVER}_")) {
        let tool = name[i + QUEST_SERVER.len()..].trim_start_matches('_');
        return format!("Quest · {tool}");
    }
    if tool_kind(name) != "memory" {
        return format!("Usando {name}");
    }
    let tool = name.rfind("memory_").map_or(name, |i| &name[i..]);
    format!("Memória · {tool}")
}

/// O texto de um resultado: string, lista de blocos ou bloco.
pub(crate) fn text_of(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(items) => {
            let texts = items.iter().map(|x| x.as_str().unwrap_or_else(|| str_of(&x["text"])));
            texts.filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n")
        }
        other => str_of(&other["text"]).into(),
    }
}

/// Tira a moldura que o Claude Code põe em volta do relatório de um subagente.
pub(crate) fn summarize(content: &Value) -> String {
    let text = text_of(content);
    let mut body = text.as_str();
    const HAND_BACK: &str = "[subagent hand-back]";
    let start = body.trim_start();
    if start.get(..HAND_BACK.len()).is_some_and(|h| h.eq_ignore_ascii_case(HAND_BACK)) {
        body = start[HAND_BACK.len()..].trim_start();
    }
    let unframed = unframe(body);
    clip(unframed.as_deref().unwrap_or(body).trim(), 4000)
}

fn unframe(text: &str) -> Option<String> {
    const MARK: &str = "the report follows:";
    // Minúsculas só em ASCII: as posições continuam valendo no texto original.
    let start = text.to_ascii_lowercase().find(MARK)? + MARK.len();
    let rest = &text[start..];
    let blank = &rest[..rest.len() - rest.trim_start().len()];
    let report = &rest[blank.rfind('\n')? + 1..];
    Some(report.split('\n').map(|l| l.strip_prefix("  ").unwrap_or(l)).collect::<Vec<_>>().join("\n"))
}

/// O Codex embrulha o comando em `"...powershell.exe" -Command '<cmd>'`: mostra o de dentro.
pub(crate) fn plain_command(command: &str) -> String {
    let text = command.trim();
    let lower = text.to_ascii_lowercase();
    let inner = lower.find("powershell").and_then(|at| {
        let flag = at + lower[at..].find("-command")?;
        let quoted = text[flag + "-command".len()..].trim();
        let quote = quoted.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
        quoted[1..].strip_suffix(quote)
    });
    inner.unwrap_or(text).trim().into()
}

/// A palavra de estado de cada CLI -> o nosso estado.
pub(crate) fn task_status(word: &str) -> TaskStatus {
    match word.to_lowercase().as_str() {
        "completed" | "complete" | "done" | "success" | "succeeded" | "shutdown" => TaskStatus::Done,
        "killed" | "stopped" | "cancelled" | "canceled" | "interrupted" | "aborted" => TaskStatus::Stopped,
        "failed" | "error" | "errored" | "declined" | "notfound" => TaskStatus::Error,
        _ => TaskStatus::Running,
    }
}
