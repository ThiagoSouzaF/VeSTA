//! Como cada CLI é aberta num chat: argumentos, ambiente e a política de permissões de cada modo.

mod claude;
pub(crate) mod codex;
pub(crate) mod drael;
mod opencode;
#[cfg(test)]
mod tests;

use std::path::Path;

use anyhow::Result;
use serde_json::Value;
use vesta_contract::ai::Provider;

use crate::{mcp, session::Turn};
pub(crate) use opencode::env as opencode_env;

pub(crate) struct Launch {
    pub exe: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub protocol: Protocol,
}

/// O que o driver precisa além da linha de comando.
pub(crate) enum Protocol {
    Claude,
    /// Parâmetros de `thread/start` e `thread/resume`.
    Codex {
        thread: Value,
    },
    OpenCode {
        model: Option<Value>,
        agent: String,
    },
    Drael,
}

pub(crate) fn command(turn: &Turn, exe: &Path) -> Result<Launch> {
    let exe = exe.to_string_lossy().into_owned();
    let (mcp_args, mut env) = mcp::tools(turn.provider, &turn.servers);
    let (args, protocol) = match turn.provider {
        Provider::Claude => (claude::args(turn, mcp_args), Protocol::Claude),
        Provider::Codex => (codex::args(turn, mcp_args), Protocol::Codex { thread: codex::thread(turn) }),
        Provider::OpenCode => {
            env.extend(opencode::env(turn));
            let protocol = Protocol::OpenCode { model: opencode::model(turn), agent: opencode::agent(turn) };
            (opencode::args(), protocol)
        }
        Provider::Drael => {
            let key = drael::key();
            let args = drael::args(turn, &exe, key.as_deref())?;
            env.extend(key.map(|k| ("DRAEL_KEY".into(), k)));
            (args, Protocol::Drael)
        }
    };
    Ok(Launch { exe, args, env, protocol })
}
