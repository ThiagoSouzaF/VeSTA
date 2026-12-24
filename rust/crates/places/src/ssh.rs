//! O `ssh` da própria pessoa, com as chaves que ela já usa (`~/.ssh` e o agente). O VeSTA não guarda senha nenhuma:
//! com BatchMode o ssh falha em vez de perguntar. Um servidor nunca visto é lembrado (`accept-new`); um cuja chave
//! mudou é recusado pelo próprio ssh. Cada comando roda num shell de login, para o PATH ser o de quando ela entra.

use std::{path::PathBuf, process::Stdio, time::Duration};

use anyhow::Result;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use vesta_contract::places::Target;

const OPTIONS: [&str; 8] = [
    "-o",
    "BatchMode=yes",
    "-o",
    "ConnectTimeout=10",
    "-o",
    "StrictHostKeyChecking=accept-new",
    "-o",
    "ServerAliveInterval=15",
];
const MAX_OUT: u64 = 16 * 1024 * 1024;
const MAX_ERR: u64 = 64_000;

/// O próprio ssh não chegou lá (sem rede, recusado, chave errada): o lugar está fora do ar, não quebrado.
#[derive(Debug)]
pub struct Offline(pub String);

impl std::fmt::Display for Offline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Offline {}

#[derive(Clone, Debug)]
pub struct Ssh {
    pub program: PathBuf,
    /// Antes das opções: só o ssh de mentira dos testes usa.
    pub args: Vec<String>,
}

#[derive(Debug)]
pub struct Output {
    /// `None`: não rodou, foi interrompido ou passou do tempo.
    pub code: Option<i32>,
    pub out: String,
    pub err: String,
}

impl Output {
    pub fn offline(&self) -> bool {
        matches!(self.code, None | Some(255))
    }

    /// As últimas linhas do que o ssh disse, para a pessoa ler.
    pub fn error(&self) -> String {
        if self.err.contains("REMOTE HOST IDENTIFICATION HAS CHANGED") {
            return "A chave do servidor mudou e o ssh recusou. Confira o motivo antes de tirar a antiga do \
                    ~/.ssh/known_hosts."
                .into();
        }
        let lines: Vec<&str> =
            self.err.trim().lines().filter(|l| !l.starts_with("Warning: Permanently added")).collect();
        let said = lines[lines.len().saturating_sub(2)..].join(" ");
        match said.is_empty() {
            true => format!("Saiu com código {}", self.code.unwrap_or(-1)),
            false => said.chars().take(300).collect(),
        }
    }
}

/// Um argumento de shell POSIX, entre aspas simples.
pub fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

async fn read(stream: Option<impl AsyncRead + Unpin>, max: u64) -> String {
    let mut bytes = Vec::new();
    if let Some(stream) = stream {
        let mut stream = stream.take(max);
        let _ = stream.read_to_end(&mut bytes).await;
        // O que passar do limite é descartado, para o programa não travar escrevendo.
        let _ = tokio::io::copy(&mut stream.into_inner(), &mut tokio::io::sink()).await;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

impl Ssh {
    /// `VESTA_SSH` (`{ "exe", "args" }`, para testes), o OpenSSH do Windows ou o `ssh` do PATH.
    pub fn system() -> Result<Self> {
        if let Ok(json) = std::env::var("VESTA_SSH") {
            #[derive(serde::Deserialize)]
            struct Program {
                exe: PathBuf,
                #[serde(default)]
                args: Vec<String>,
            }
            let program: Program = serde_json::from_str(&json)?;
            return Ok(Self { program: program.exe, args: program.args });
        }
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let own = PathBuf::from(root).join("System32").join("OpenSSH").join("ssh.exe");
        let program = if own.is_file() { own } else { "ssh".into() };
        Ok(Self { program, args: Vec::new() })
    }

    /// Nunca falha por o comando ter falhado: quem chama lê o código.
    pub async fn sh(&self, target: &Target, script: &str, stdin: &[u8], limit: Duration) -> Output {
        let failed = |err: String| Output { code: None, out: String::new(), err };
        let child = vesta_proc::command(&self.program)
            .args(&self.args)
            .args(OPTIONS)
            .args(["-p", &target.port.to_string(), &target.host])
            .arg(format!("sh -lc {}", quote(script)))
            .stdin(Stdio::piped())
            .kill_on_drop(true)
            .spawn();
        let mut child = match child {
            Ok(child) => child,
            Err(e) => return failed(format!("Não deu para abrir o ssh: {e}")),
        };
        let input = child.stdin.take();
        let run = async {
            let write = async {
                if let Some(mut input) = input {
                    let _ = input.write_all(stdin).await;
                }
            };
            let (_, out, err) =
                tokio::join!(write, read(child.stdout.take(), MAX_OUT), read(child.stderr.take(), MAX_ERR));
            let code = child.wait().await.ok().and_then(|status| status.code());
            Output { code, out, err }
        };
        match tokio::time::timeout(limit, run).await {
            Ok(output) => output,
            Err(_) => failed(format!("Sem resposta em {} s", limit.as_secs())),
        }
    }
}
