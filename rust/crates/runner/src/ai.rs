//! Uma chamada à IA sem ninguém acompanhando: o pedido entra, a resposta sai.

use std::{path::PathBuf, sync::Arc, time::Duration};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use vesta_ai::{Answer, Session, Signal, Turn};
use vesta_contract::usage::Tokens;

/// Quem abre a IA. No app é [`vesta_ai::start`]; nos testes, uma IA de mentira.
pub type Starter = Arc<dyn Fn(Turn) -> Result<Session> + Send + Sync>;

/// Os tokens no formato gravado em `runs/`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub input: u64,
    pub cached: u64,
    pub output: u64,
}

impl Usage {
    fn add(&mut self, t: &Tokens) {
        self.input += t.input_tokens;
        self.cached += t.cache_tokens;
        self.output += t.output_tokens;
    }
}

#[derive(Default)]
pub(crate) struct Reply {
    pub text: String,
    /// Vazio: deu certo.
    pub error: String,
}

/// Abre a IA e espera o processo terminar; passou de `timeout`, é interrompida. Soma o gasto em `usage`.
pub(crate) async fn ask(start: &Starter, turn: Turn, timeout: Duration, usage: &mut Option<Usage>) -> Reply {
    let Session { mut signals, control } = match start(turn) {
        Ok(session) => session,
        Err(e) => return Reply { error: format!("{e:#}"), ..Default::default() },
    };
    let mut reply = Reply { error: "A IA encerrou sem responder".into(), ..Default::default() };
    let answer = async {
        while let Some(signal) = signals.recv().await {
            match signal {
                Signal::Cost(tokens) => usage.get_or_insert_default().add(&tokens),
                Signal::Ask(_, answer) => {
                    let message = "Ninguém está acompanhando: a ação não foi aprovada.".into();
                    let _ = answer.send(Answer { allow: false, message });
                }
                Signal::TurnEnded { text, error, .. } => {
                    reply = Reply { text, error: error.unwrap_or_default() };
                }
                Signal::Exited => break,
                _ => {}
            }
        }
    };
    if tokio::time::timeout(timeout, answer).await.is_err() {
        control.stop();
        // Dá tempo de o processo e os filhos dele serem encerrados antes de o executor sair.
        let drain = async { while !matches!(signals.recv().await, None | Some(Signal::Exited)) {} };
        let _ = tokio::time::timeout(Duration::from_secs(10), drain).await;
        let minutes = timeout.as_secs() / 60;
        return Reply { error: format!("Passou de {minutes} min e foi interrompido."), ..Default::default() };
    }
    reply
}

/// O que muda de uma chamada para outra dentro da mesma execução.
pub(crate) struct Call {
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub timeout: Duration,
}
