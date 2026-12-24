//! Como cada CLI recebe os servidores MCP do VeSTA: só neste processo, com o token pelo ambiente.

use serde_json::{Map, Value, json};
use vesta_contract::ai::Provider;

use crate::session::McpServer;

pub(crate) const MEMORY_SERVER: &str = "vesta-memory";
pub(crate) const QUEST_SERVER: &str = "vesta-quest";

/// (argumentos, ambiente). O Drael recebe os servidores por arquivo, no driver dele.
pub(crate) fn tools(provider: Provider, servers: &[McpServer]) -> (Vec<String>, Vec<(String, String)>) {
    if servers.is_empty() || provider == Provider::Drael {
        return Default::default();
    }
    let mut env: Vec<(String, String)> =
        servers.iter().map(|s| (s.token_env.clone(), s.token.clone())).collect();
    let mut args = Vec::new();
    match provider {
        Provider::Claude => {
            let config: Map<String, Value> = servers
                .iter()
                .map(|s| {
                    let auth = format!("Bearer ${{{}}}", s.token_env);
                    let server =
                        json!({ "type": "http", "url": s.url, "headers": { "Authorization": auth } });
                    (s.name.clone(), server)
                })
                .collect();
            args.extend(["--mcp-config".into(), json!({ "mcpServers": config }).to_string()]);
            args.push("--allowedTools".into());
            args.extend(servers.iter().map(|s| format!("mcp__{}", s.name)));
        }
        Provider::Codex => {
            for s in servers {
                let key = format!("mcp_servers.{}.", s.name);
                for setting in [
                    format!("url=\"{}\"", s.url),
                    format!("bearer_token_env_var=\"{}\"", s.token_env),
                    "default_tools_approval_mode=\"approve\"".into(),
                ] {
                    args.extend(["-c".into(), format!("{key}{setting}")]);
                }
            }
        }
        _ => {
            let config: Map<String, Value> = servers
                .iter()
                .map(|s| {
                    let auth = format!("Bearer {{env:{}}}", s.token_env);
                    let server = json!({ "type": "remote", "url": s.url, "enabled": true, "oauth": false,
                        "headers": { "Authorization": auth } });
                    (s.name.clone(), server)
                })
                .collect();
            env.push(("OPENCODE_CONFIG_CONTENT".into(), json!({ "mcp": config }).to_string()));
        }
    }
    (args, env)
}
