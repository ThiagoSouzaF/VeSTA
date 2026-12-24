//! Claude Code em stream-json nos dois sentidos.

use vesta_contract::ai::Mode;

use crate::{mcp::QUEST_SERVER, session::Turn};

/// O que o chat de uma quest (só consulta) nunca faz: ele age na quest só pelo MCP dela.
const LEAD_DENIED: [&str; 7] =
    ["Edit", "Write", "MultiEdit", "NotebookEdit", "Bash", "PowerShell", "Monitor"];

fn permission(turn: &Turn) -> Vec<&'static str> {
    // O modo plan faz o próprio modelo recusar qualquer ação. O chat de quest precisa agir pelo MCP, então roda no modo
    // padrão com tudo que edita ou executa negado e sem canal de pergunta.
    let lead = turn.mode == Mode::Read && turn.servers.iter().any(|s| s.name == QUEST_SERVER);
    if lead {
        return ["--permission-mode", "default", "--disallowedTools"]
            .into_iter()
            .chain(LEAD_DENIED)
            .collect();
    }
    match turn.mode {
        Mode::Read => vec!["--permission-mode", "plan", "--permission-prompts", "none"],
        // Mesmo com acesso completo o Claude pergunta sobre arquivos protegidos: isso também vai para a pessoa.
        Mode::Edit => vec!["--permission-mode", "bypassPermissions", "--permission-prompt-tool", "stdio"],
        Mode::Ask => vec!["--permission-mode", "default", "--permission-prompt-tool", "stdio"],
    }
}

pub(super) fn args(turn: &Turn, mcp: Vec<String>) -> Vec<String> {
    let mut args: Vec<String> = [
        "--print",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
    ]
    .into_iter()
    .chain(permission(turn))
    .map(String::from)
    .collect();
    args.extend(mcp);
    // Os anexos ficam fora do projeto: o Claude os lê sem perguntar.
    for dir in turn.read_dirs.iter().filter(|d| d.exists()) {
        args.extend(["--add-dir".into(), dir.to_string_lossy().into_owned()]);
    }
    if !turn.model.is_empty() {
        args.extend(["--model".into(), turn.model.clone()]);
    }
    if let Some(effort) = turn.effort {
        args.extend(["--effort".into(), effort.id().into()]);
    }
    if let Some(session) = &turn.session {
        args.extend(["--resume".into(), session.clone()]);
    }
    args
}
