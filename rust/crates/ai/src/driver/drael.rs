//! Drael: o prompt entra pelo stdin e a resposta sai em linhas JSON. Cada turno usa uma cópia temporária da
//! configuração, com os servidores MCP do VeSTA, apagada no fim.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use tokio::sync::mpsc;

use super::{Out, next_order, process::Output, process::Process};
use crate::{
    command::{Launch, drael::config_dir, drael::read_json},
    prompt::Prompt,
    session::{McpServer, Order, Signal, Turn},
};

/// Onde os anexos ficam, dentro da pasta de trabalho.
const COPIES: &str = ".vesta-anexos";

fn url_env(server: &McpServer) -> String {
    format!("{}_URL", server.token_env.strip_suffix("_TOKEN").unwrap_or(&server.token_env))
}

/// Monta `<temp>/drael` a partir da configuração da pessoa (só leitura da original).
fn prepare(source: &Path, temp: &Path, servers: &[McpServer]) -> Result<()> {
    let dir = temp.join("drael");
    fs::create_dir_all(&dir)?;
    let mut settings = read_json(&source.join("config.json"));
    if !settings.is_object() {
        settings = json!({});
    }
    settings["update"] = "notify".into();
    fs::write(dir.join("config.json"), settings.to_string())?;
    for file in ["trusted.json", "oauth.json"] {
        if source.join(file).exists() {
            fs::copy(source.join(file), dir.join(file))?;
        }
    }
    let mut mcp = read_json(&source.join("mcp.json"));
    if !mcp.is_object() {
        mcp = json!({});
    }
    if !servers.is_empty() {
        let mut all: Map<String, Value> = mcp["mcpServers"].as_object().cloned().unwrap_or_default();
        for s in servers {
            let auth = format!("Bearer ${{{}}}", s.token_env);
            let entry =
                json!({ "url": format!("${{{}}}", url_env(s)), "headers": { "Authorization": auth } });
            all.insert(s.name.clone(), entry);
        }
        mcp["mcpServers"] = all.into();
    }
    fs::write(dir.join("mcp.json"), mcp.to_string())?;
    Ok(())
}

/// O `read_file` do Drael só alcança a pasta em que ele trabalha: os anexos ficam lá durante o turno, citados pelo
/// caminho relativo.
fn expose(turn: &Turn) -> Result<(Prompt, Option<Copies>)> {
    let mut prompt = turn.prompt.clone();
    if prompt.attachments.is_empty() {
        return Ok((prompt, None));
    }
    let base = turn.cwd.join(COPIES);
    fs::create_dir_all(&base)?;
    let copies = Copies { dir: Some(tempfile::tempdir_in(&base)?), base };
    let dir = copies.dir.as_ref().map(|d| d.path().to_owned()).unwrap_or_default();
    for a in &mut prompt.attachments {
        let name = Path::new(&a.path).file_name().context("O anexo não tem nome")?;
        let copy = dir.join(name);
        fs::copy(&a.path, &copy).with_context(|| format!("O anexo {} não está mais no disco", a.name))?;
        let shown = copy.strip_prefix(&turn.cwd).unwrap_or(&copy);
        a.path = shown.to_string_lossy().replace('\\', "/");
    }
    Ok((prompt, Some(copies)))
}

struct Copies {
    dir: Option<tempfile::TempDir>,
    base: PathBuf,
}
impl Drop for Copies {
    fn drop(&mut self) {
        self.dir.take();
        // Só sai quando nenhum outro chat a usa.
        let _ = fs::remove_dir(&self.base);
    }
}

pub(super) fn start(
    turn: Turn,
    launch: Launch,
    mut out: Out,
    mut orders: mpsc::UnboundedReceiver<Order>,
) -> Result<()> {
    let temp = tempfile::Builder::new().prefix("vesta-drael-").tempdir()?;
    prepare(&config_dir(), temp.path(), &turn.servers).context("Não deu para preparar o Drael")?;
    let mut env = vec![("XDG_CONFIG_HOME".to_string(), temp.path().to_string_lossy().into_owned())];
    for s in &turn.servers {
        env.push((url_env(s), s.url.clone()));
        env.push((s.token_env.clone(), s.token.clone()));
    }
    let mut process = Process::spawn(&turn, &launch, &env, false)?;
    let (prompt, copies) = expose(&turn)?;
    process.write(prompt.text_for(turn.provider));
    process.close_input();
    tokio::spawn(async move {
        let listener = out.tx.clone();
        let mut stopped = false;
        let code = loop {
            tokio::select! {
                output = process.next() => match output {
                    Output::Line(line) => {
                        if let Ok(event) = serde_json::from_str(&line) {
                            out.accept(&event);
                        }
                    }
                    Output::Exit(code) => break code,
                },
                order = next_order(&mut orders) => if matches!(order, Order::Stop | Order::StopFollowing) {
                    stopped = true;
                    process.kill_tree();
                },
                _ = listener.closed(), if !stopped => {
                    stopped = true;
                    process.kill_tree();
                }
            }
        };
        out.turn_ended((code != 0).then(|| (code, process.stderr())), stopped, false);
        // As cópias das credenciais saem antes de avisar que acabou.
        drop((temp, copies));
        out.send(Signal::Exited);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachments_live_in_the_folder_only_during_the_turn() {
        let (home, cwd) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let file = home.path().join("nota.pdf");
        fs::write(&file, "x").unwrap();
        let note = vesta_contract::attachments::Attachment {
            name: "nota.pdf".into(),
            path: file.to_string_lossy().into(),
            ..Default::default()
        };
        let prompt = Prompt { text: "leia".into(), attachments: vec![note], ..Default::default() };
        let turn = Turn { cwd: cwd.path().into(), prompt, ..Default::default() };
        let (shown, copies) = expose(&turn).unwrap();
        let path = &shown.attachments[0].path;
        assert!(path.starts_with(".vesta-anexos/") && cwd.path().join(path).exists());
        drop(copies);
        assert_eq!(fs::read_dir(cwd.path()).unwrap().count(), 0);
    }

    #[test]
    fn the_temporary_config_gets_the_servers_without_the_token() {
        let source = tempfile::tempdir().unwrap();
        fs::write(source.path().join("mcp.json"), r#"{"mcpServers":{"meu":{"url":"x"}}}"#).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let server = McpServer {
            name: "vesta-memory".into(),
            url: "http://127.0.0.1:1".into(),
            token: "segredo-de-teste".into(),
            token_env: "VESTA_MEMORY_TOKEN".into(),
        };
        prepare(source.path(), temp.path(), &[server]).unwrap();
        let mcp = fs::read_to_string(temp.path().join("drael/mcp.json")).unwrap();
        assert!(mcp.contains("meu") && mcp.contains("${VESTA_MEMORY_URL}") && !mcp.contains("segredo"));
    }
}
