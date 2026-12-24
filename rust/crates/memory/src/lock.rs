//! A identidade do servidor (porta e token) e a trava da pasta de dados: achar, adotar ou encerrar o servidor que uma
//! execução anterior deixou, e explicar por que um início falhou.

use std::{fs, path::Path, time::Duration};

use anyhow::Result;
use serde_json::{Value, json};

/// Guardada para a porta e o token não mudarem: os eventos da fila em disco apontam para eles. O formato é o do app
/// antigo, que usa a mesma pasta.
#[derive(Clone, Debug, PartialEq)]
pub struct Identity {
    pub port: u16,
    pub token: String,
}

impl Identity {
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn read(dir: &Path) -> Option<Self> {
        let value: Value = serde_json::from_slice(&fs::read(dir.join("vesta-server.json")).ok()?).ok()?;
        let port = u16::try_from(value["port"].as_u64()?).ok()?;
        let token = value["token"].as_str().filter(|t| t.len() >= 16)?.to_owned();
        Some(Self { port, token })
    }

    pub fn write(&self, dir: &Path) -> Result<()> {
        write_atomic(
            &dir.join("vesta-server.json"),
            &json!({ "port": self.port, "token": self.token }).to_string(),
        )
    }
}

pub fn write_atomic(file: &Path, text: &str) -> Result<()> {
    let temp = file.with_extension("tmp");
    fs::write(&temp, text)?;
    fs::rename(&temp, file)?;
    Ok(())
}

/// O nome do programa de um PID, ou `None` se ele não existe mais.
pub async fn image_of(pid: u32) -> Option<String> {
    let filter = format!("PID eq {pid}");
    let output = vesta_proc::command("tasklist.exe").args(["/FI", &filter, "/FO", "CSV", "/NH"]).output();
    let output = tokio::time::timeout(Duration::from_secs(10), output).await.ok()?.ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.trim().strip_prefix('"')?.split('"').next().map(str::to_owned)
}

pub async fn kill(pid: u32) {
    let _ = vesta_proc::command("taskkill.exe").args(["/PID", &pid.to_string(), "/F"]).output().await;
}

/// O que fazer com quem está segurando a pasta.
#[derive(Debug, Default, PartialEq)]
pub struct Reclaimed {
    /// Um servidor de pé que aceita a nossa identidade: é reaproveitado.
    pub adopted: Option<u32>,
    /// Um servidor nosso que não responde: precisa ser encerrado.
    pub kill: Option<u32>,
}

fn pid_in(file: &Path) -> Option<u32> {
    let text = fs::read_to_string(file).ok()?;
    let digits: String =
        text.trim().trim_start_matches("pid=").chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|pid| *pid > 0 && *pid != std::process::id())
}

/// Olha quem segura a pasta: `vesta-server.pid` (escrito por nós) e `.serve.lock.holder` (`pid=N`, do servidor).
/// Um PID que sumiu ou hoje é de outro programa só deixa arquivo velho, que é apagado. Um ai-memory que responde é
/// adotado; um que não responde só é encerrado se foi o VeSTA que o iniciou.
pub async fn reclaim(dir: &Path, responds: bool, image: impl AsyncFn(u32) -> Option<String>) -> Reclaimed {
    let mut out = Reclaimed::default();
    let ours = dir.join("vesta-server.pid");
    let started_by_us = pid_in(&ours);
    for file in [ours, dir.join(".serve.lock.holder")] {
        let Some(pid) = pid_in(&file) else {
            let _ = fs::remove_file(&file);
            continue;
        };
        if !image(pid).await.is_some_and(|name| name.to_lowercase().contains("ai-memory")) {
            let _ = fs::remove_file(&file);
        } else if responds {
            out.adopted = Some(pid);
        } else if started_by_us == Some(pid) {
            out.kill = Some(pid);
            let _ = fs::remove_file(&file);
        }
    }
    out
}

/// O que dizer à pessoa quando o servidor não sobe.
pub fn explain(log: &str) -> String {
    let lower = log.to_lowercase();
    if let Some(at) = lower.find("another ai-memory serve process appears to be using")
        && let Some(pid) = lower[at..].split("pid=").nth(1)
    {
        let pid: String = pid.chars().take_while(char::is_ascii_digit).collect();
        return format!(
            "Outro processo do AI Memory (pid {pid}) está usando a pasta de memória e não respondeu. \
             Feche o ai-memory.exe desse pid e reabra o VeSTA."
        );
    }
    log.trim().lines().last().unwrap_or("O AI Memory não iniciou").to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            fs::write(dir.path().join(name), text).unwrap();
        }
        dir
    }

    #[tokio::test]
    async fn a_dead_or_reused_pid_is_never_touched_only_its_file_goes() {
        for image in [None, Some("chrome.exe".to_owned())] {
            let dir = dir(&[(".serve.lock.holder", "pid=777\n"), ("vesta-server.pid", "777")]);
            let out = reclaim(dir.path(), true, async |_| image.clone()).await;
            assert_eq!(out, Reclaimed::default());
            assert!(!dir.path().join(".serve.lock.holder").exists());
            assert!(!dir.path().join("vesta-server.pid").exists());
        }
    }

    #[tokio::test]
    async fn a_live_server_is_adopted_and_a_silent_one_ends_only_if_we_started_it() {
        let ai = async |_| Some("ai-memory.exe".to_owned());
        let theirs = dir(&[(".serve.lock.holder", "pid=555\n")]);
        assert_eq!(reclaim(theirs.path(), true, ai).await.adopted, Some(555));
        assert_eq!(reclaim(theirs.path(), false, ai).await, Reclaimed::default());
        assert!(theirs.path().join(".serve.lock.holder").exists());

        let ours = dir(&[(".serve.lock.holder", "pid=555\n"), ("vesta-server.pid", "555")]);
        assert_eq!(reclaim(ours.path(), false, ai).await.kill, Some(555));
    }

    #[test]
    fn the_lock_message_becomes_something_actionable() {
        let m = explain("Error: another ai-memory serve process appears to be using C:\\x (pid=12345)");
        assert!(m.contains("pid 12345") && m.contains("ai-memory.exe"));
        assert_eq!(explain("boom\nlast line"), "last line");
    }
}
