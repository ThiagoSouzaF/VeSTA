//! O processo de uma CLI: linhas de entrada e saída, o fim do stderr e o grupo de processos.

use std::{
    path::Path,
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context, Result};
use serde_json::Value;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Child,
    sync::mpsc,
    task::JoinHandle,
};
use vesta_proc::Job;

use crate::{command::Launch, session::Turn};

const MAX_LINE: usize = 2_000_000;
const STDERR_TAIL: usize = 6000;

pub(super) enum Output {
    Line(String),
    Exit(i32),
}

pub(super) struct Process {
    child: Child,
    job: Option<Job>,
    input: Option<mpsc::UnboundedSender<String>>,
    lines: mpsc::UnboundedReceiver<String>,
    errors: Arc<Mutex<String>>,
    error_reader: Option<JoinHandle<()>>,
    exit: Option<i32>,
}

/// Lê pedaços e entrega linha a linha; uma linha sem fim é descartada.
async fn read_lines(mut source: impl AsyncRead + Unpin, lines: mpsc::UnboundedSender<String>) {
    let (mut buffer, mut chunk) = (Vec::new(), [0; 8192]);
    while let Ok(n @ 1..) = source.read(&mut chunk).await {
        buffer.extend_from_slice(&chunk[..n]);
        while let Some(end) = buffer.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buffer.drain(..=end).collect();
            let _ = lines.send(String::from_utf8_lossy(&line).trim().into());
        }
        if buffer.len() > MAX_LINE {
            buffer.clear();
        }
    }
    let _ = lines.send(String::from_utf8_lossy(&buffer).trim().into());
}

async fn read_tail(mut source: impl AsyncRead + Unpin, tail: Arc<Mutex<String>>) {
    let mut chunk = [0; 4096];
    while let Ok(n @ 1..) = source.read(&mut chunk).await {
        let mut tail = tail.lock().expect("ninguém entra em pânico com o stderr");
        tail.push_str(&String::from_utf8_lossy(&chunk[..n]));
        let extra = tail.len().saturating_sub(STDERR_TAIL);
        let cut = (extra..=tail.len()).find(|i| tail.is_char_boundary(*i)).unwrap_or(0);
        tail.drain(..cut);
    }
}

impl Process {
    /// `server`: um servidor que não pode sobrar se o VeSTA fechar no meio.
    pub fn spawn(turn: &Turn, launch: &Launch, extra: &[(String, String)], server: bool) -> Result<Self> {
        let mut command = vesta_proc::command(&launch.exe);
        command
            .args(&launch.args)
            .envs(turn.env.iter().map(|(k, v)| (k, v)))
            .envs(launch.env.iter().map(|(k, v)| (k, v)))
            .envs(extra.iter().map(|(k, v)| (k, v)))
            .stdin(if server { Stdio::null() } else { Stdio::piped() })
            .kill_on_drop(server);
        if turn.cwd != Path::new("") {
            command.current_dir(&turn.cwd);
        }
        let mut child =
            command.spawn().with_context(|| format!("Não deu para abrir {}", turn.provider.name()))?;
        // Um processo que já saiu não entra num grupo, e também não precisa.
        let job = Job::of(&child).ok();
        let input = child.stdin.take().map(|mut stdin| {
            let (sender, mut receiver) = mpsc::unbounded_channel::<String>();
            tokio::spawn(async move {
                while let Some(text) = receiver.recv().await {
                    if stdin.write_all(text.as_bytes()).await.is_err() {
                        break;
                    }
                }
            });
            sender
        });
        let (sender, lines) = mpsc::unbounded_channel();
        tokio::spawn(read_lines(child.stdout.take().expect("stdout foi pedido"), sender));
        let errors = Arc::new(Mutex::new(String::new()));
        let stderr = child.stderr.take().expect("stderr foi pedido");
        let error_reader = Some(tokio::spawn(read_tail(stderr, errors.clone())));
        Ok(Self { child, job, input, lines, errors, error_reader, exit: None })
    }

    /// A próxima linha do stdout ou o fim do processo.
    pub async fn next(&mut self) -> Output {
        loop {
            if let Some(code) = self.exit {
                // Um processo que a CLI deixou rodando pode segurar a saída aberta: não espera por ele.
                return match tokio::time::timeout(Duration::from_millis(300), self.lines.recv()).await {
                    Ok(Some(line)) => Output::Line(line),
                    _ => {
                        if let Some(reader) = self.error_reader.take() {
                            let _ = tokio::time::timeout(Duration::from_millis(300), reader).await;
                        }
                        Output::Exit(code)
                    }
                };
            }
            tokio::select! {
                Some(line) = self.lines.recv() => return Output::Line(line),
                status = self.child.wait() => self.exit = Some(status.ok().and_then(|s| s.code()).unwrap_or(-1)),
            }
        }
    }

    pub fn write(&self, text: String) {
        if let Some(input) = &self.input {
            let _ = input.send(text);
        }
    }

    pub fn send(&self, message: &Value) {
        self.write(format!("{message}\n"));
    }

    pub fn close_input(&mut self) {
        self.input = None;
    }

    /// Encerra a CLI e tudo o que ela iniciou.
    pub fn kill_tree(&mut self) {
        if let Some(job) = &self.job {
            job.kill();
        }
        self.kill_alone();
    }

    /// Só a CLI: o que ela deixou rodando continua.
    pub fn kill_alone(&mut self) {
        let _ = self.child.start_kill();
    }

    pub fn stderr(&self) -> String {
        self.errors.lock().expect("ninguém entra em pânico com o stderr").clone()
    }

    pub fn add_error(&self, line: &str) {
        let mut errors = self.errors.lock().expect("ninguém entra em pânico com o stderr");
        errors.push('\n');
        errors.extend(line.chars().take(1000));
    }
}
