//! A fila em disco dos eventos que o servidor não recebeu. Depois de uma queda, eles são apontados para o servidor
//! atual e entregues pelo próprio binário.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::Result;
use serde_json::{Value, json};
use vesta_contract::memory::Endpoint;

use crate::lock::write_atomic;

fn files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir.join("hook-spool")) else { return Vec::new() };
    entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect()
}

pub fn count(dir: &Path) -> usize {
    files(dir).len()
}

/// Cada evento guarda a URL do servidor de quando entrou na fila. Os locais passam a apontar para o atual, com o token
/// dele; os de fora ficam como estão. Devolve quantos arquivos mudaram.
pub fn retarget(dir: &Path, base: &str, token: &str) -> usize {
    files(dir).iter().filter(|file| retarget_one(file, base, token).unwrap_or(false)).count()
}

fn retarget_one(file: &Path, base: &str, token: &str) -> Result<bool> {
    let mut item: Value = serde_json::from_slice(&fs::read(file)?)?;
    let mut url = reqwest::Url::parse(item["url"].as_str().unwrap_or_default())?;
    if !matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")) {
        return Ok(false);
    }
    let target = reqwest::Url::parse(base)?;
    let stale_token = item["auth_mode"] != "static" || item["token"] != token;
    if url.origin() == target.origin() && !stale_token {
        return Ok(false);
    }
    let _ = url.set_port(target.port());
    let _ = url.set_host(target.host_str());
    item["url"] = json!(url.as_str());
    item["auth_mode"] = json!("static");
    item["token"] = json!(token);
    write_atomic(file, &item.to_string())?;
    Ok(true)
}

/// Pede ao binário que entregue a fila. Pode ser repetido sem problema. Devolve quantos arquivos sobraram.
pub async fn drain(exe: &Path, dir: &Path, endpoint: &Endpoint) -> usize {
    let base = endpoint.url.trim_end_matches("/mcp");
    retarget(dir, base, &endpoint.token);
    if count(dir) > 0 {
        let child = vesta_proc::command(exe)
            .arg("--data-dir")
            .arg(dir)
            .args(["recover", "--json"])
            .env("AI_MEMORY_AUTH_TOKEN", &endpoint.token)
            .env("AI_MEMORY_SERVER_URL", base)
            .kill_on_drop(true)
            .output();
        // Uma falha deixa os arquivos na fila para a próxima vez.
        let _ = tokio::time::timeout(Duration::from_secs(60), child).await;
    }
    count(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_events_follow_the_current_server_and_others_stay() {
        let dir = tempfile::tempdir().unwrap();
        let spool = dir.path().join("hook-spool");
        fs::create_dir_all(&spool).unwrap();
        for (name, url) in
            [("a", "http://127.0.0.1:1/hook?event=stop"), ("b", "https://memoria.example.com/hook")]
        {
            let item = json!({ "url": url, "body": "{}", "auth_mode": "none" });
            fs::write(spool.join(format!("{name}.json")), item.to_string()).unwrap();
        }
        fs::write(spool.join("quebrado.json"), "{").unwrap();
        let read =
            |name: &str| -> Value { serde_json::from_slice(&fs::read(spool.join(name)).unwrap()).unwrap() };

        assert_eq!(retarget(dir.path(), "http://127.0.0.1:5000", "tok"), 1);
        let a = read("a.json");
        assert_eq!(a["url"], "http://127.0.0.1:5000/hook?event=stop");
        assert_eq!((&a["auth_mode"], &a["token"]), (&json!("static"), &json!("tok")));
        assert!(read("b.json")["url"].as_str().unwrap().starts_with("https://memoria"));
        assert_eq!(retarget(dir.path(), "http://127.0.0.1:5000", "tok"), 0, "repetir não muda nada");
        assert_eq!(count(dir.path()), 3);
    }
}
