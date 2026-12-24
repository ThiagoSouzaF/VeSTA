//! Drael: só impressão, sem canal de aprovação e sem sessões (o histórico vai no prompt).

use std::{env, fs, path::Path, path::PathBuf};

use anyhow::{Result, bail};
use serde_json::Value;
use vesta_contract::ai::Mode;

use crate::{locate::home, mcp::MEMORY_SERVER, session::Turn};

pub(crate) fn config_dir() -> PathBuf {
    let base = env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from);
    base.unwrap_or_else(|| home().join(".config")).join("drael")
}

pub(crate) fn read_json(file: &Path) -> Value {
    fs::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// A chave do login do próprio Drael, ou a que o OpenCode usa para o servidor oficial.
pub(crate) fn key() -> Option<String> {
    let filled = |k: String| (!k.trim().is_empty()).then(|| k.trim().to_string());
    if let Some(key) = env::var("DRAEL_KEY").ok().and_then(filled) {
        return Some(key);
    }
    if let Some(key) = fs::read_to_string(config_dir().join("credential")).ok().and_then(filled) {
        return Some(key);
    }
    let config = read_json(&home().join(r".config\opencode\opencode.json"));
    let options = &config["provider"]["drael"]["options"];
    let official = options["baseURL"].as_str()?.trim_end_matches('/') == "https://drael.sh/v1";
    options["apiKey"].as_str().filter(|k| official && k.starts_with("dk-")).map(Into::into)
}

/// `exe` é o node.exe que vem com o Drael; o script fica uma pasta acima.
pub(crate) fn script(exe: &str) -> String {
    let dir = Path::new(exe).parent().and_then(Path::parent).unwrap_or(Path::new(""));
    dir.join("drael.js").to_string_lossy().into_owned()
}

pub(super) fn args(turn: &Turn, exe: &str, key: Option<&str>) -> Result<Vec<String>> {
    if turn.mode == Mode::Ask {
        bail!(
            "O harness Drael não recebe aprovações pelo chat. Use Consultar, Acesso completo ou o terminal nativo."
        );
    }
    if !["", "drael-v1", "drael/drael-v1"].contains(&turn.model.as_str()) {
        bail!("O harness Drael usa o modelo drael-v1.");
    }
    if key.is_none() {
        bail!("Entre com drael login no terminal ou configure sua chave no OpenCode.");
    }
    let mode = if turn.mode == Mode::Read { "plan" } else { "bypass" };
    let mut args = vec![script(exe)];
    args.extend(["-p", "--output-format", "stream", "--max-turns", "64", "--mode", mode].map(String::from));
    if !turn.servers.is_empty() {
        args.push("--allowed-tools".into());
        // A memória fica fora de chats só de consulta; o chat de quest precisa das ferramentas dele.
        let allowed = turn.servers.iter().filter(|s| turn.mode != Mode::Read || s.name != MEMORY_SERVER);
        args.extend(allowed.map(|s| format!("{}__*", s.name)));
    }
    Ok(args)
}
