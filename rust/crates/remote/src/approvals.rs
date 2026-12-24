//! O que um celular pede e só vale com um "sim" neste computador: parear e dar acesso completo. Sem resposta, erro ou
//! tela fechada, nada é concedido.

use std::{
    sync::{Mutex, MutexGuard},
    time::Duration,
};

use anyhow::{Context, Result};
use tokio::sync::oneshot;
use vesta_contract::{Event, event::Domain, new_id, now, remote::RemoteApproval};
use vesta_hub::Hub;

const MAX_WAITING: usize = 3;

#[derive(Debug, PartialEq)]
pub enum Verdict {
    Yes,
    No,
    Timeout,
    Busy,
}

pub struct Approvals {
    hub: Hub,
    limit: Duration,
    waiting: Mutex<Vec<(RemoteApproval, oneshot::Sender<bool>)>>,
}

/// Tira o pedido da fila quando a espera acaba, inclusive se o celular desistir e a conexão cair.
struct Pending<'a>(&'a Approvals, String);

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        let mut waiting = self.0.waiting();
        let before = waiting.len();
        waiting.retain(|(a, _)| a.id != self.1);
        if waiting.len() != before {
            drop(waiting);
            self.0.changed();
        }
    }
}

impl Approvals {
    pub fn new(hub: Hub, limit: Duration) -> Self {
        Self { hub, limit, waiting: Mutex::default() }
    }

    fn waiting(&self) -> MutexGuard<'_, Vec<(RemoteApproval, oneshot::Sender<bool>)>> {
        self.waiting.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn changed(&self) {
        self.hub.emit(Event::Changed(Domain::Remote));
    }

    pub async fn ask(&self, message: String, detail: &str, ok_label: &str) -> Verdict {
        let (sender, answer) = oneshot::channel();
        let approval = RemoteApproval {
            id: new_id(),
            message,
            detail: detail.into(),
            ok_label: ok_label.into(),
            expires_at: now() + self.limit.as_millis() as i64,
        };
        let id = approval.id.clone();
        {
            let mut waiting = self.waiting();
            if waiting.len() >= MAX_WAITING {
                return Verdict::Busy;
            }
            waiting.push((approval, sender));
        }
        let _pending = Pending(self, id);
        self.changed();
        match tokio::time::timeout(self.limit, answer).await {
            Ok(Ok(true)) => Verdict::Yes,
            Ok(_) => Verdict::No,
            Err(_) => Verdict::Timeout,
        }
    }

    pub fn list(&self) -> Vec<RemoteApproval> {
        self.waiting().iter().map(|(a, _)| a.clone()).collect()
    }

    pub fn answer(&self, id: &str, allow: bool) -> Result<()> {
        let mut waiting = self.waiting();
        let at = waiting.iter().position(|(a, _)| a.id == id);
        let (_, sender) = waiting.remove(at.context("Este pedido já foi respondido ou expirou")?);
        drop(waiting);
        // Se o celular desistiu nesse meio tempo, não há a quem responder.
        let _ = sender.send(allow);
        self.changed();
        Ok(())
    }

    /// Ao desligar o controle remoto: tudo que esperava é recusado.
    pub fn refuse_all(&self) {
        self.waiting().clear();
        self.changed();
    }
}
