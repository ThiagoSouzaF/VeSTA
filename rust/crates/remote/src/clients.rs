//! Os aparelhos com o WebSocket aberto. Um celular lento perde eventos em vez de encher a memória, e é avisado para
//! recarregar quando esvaziar.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

use tokio::sync::{mpsc, watch};

const MAX_QUEUED: usize = 1 << 20;
const RESYNC: &str = r#"{"t":"resync"}"#;

struct Client {
    device: String,
    send: mpsc::UnboundedSender<String>,
    queued: Arc<AtomicUsize>,
    stale: bool,
    close: watch::Sender<u16>,
}

/// A ponta que a conexão usa.
pub struct Inbox {
    pub id: u64,
    pub messages: mpsc::UnboundedReceiver<String>,
    /// Quanto está na fila; a conexão desconta o que já enviou.
    pub queued: Arc<AtomicUsize>,
    /// O código com que fechar.
    pub close: watch::Receiver<u16>,
}

#[derive(Default)]
pub struct Clients {
    all: Mutex<HashMap<u64, Client>>,
    next: AtomicU64,
}

impl Client {
    fn push(&mut self, text: &str) {
        let queued = self.queued.load(Ordering::SeqCst);
        if self.stale {
            if queued > MAX_QUEUED / 4 {
                return;
            }
            self.stale = false;
            self.put(RESYNC);
        } else if queued > MAX_QUEUED {
            self.stale = true;
            return;
        }
        self.put(text);
    }

    fn put(&self, text: &str) {
        self.queued.fetch_add(text.len(), Ordering::SeqCst);
        // Conexão já fechando: não há a quem entregar.
        let _ = self.send.send(text.into());
    }
}

impl Clients {
    fn all(&self) -> MutexGuard<'_, HashMap<u64, Client>> {
        self.all.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn add(&self, device: &str) -> Inbox {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (send, messages) = mpsc::unbounded_channel();
        let (close, closed) = watch::channel(0);
        let queued = Arc::new(AtomicUsize::new(0));
        let client = Client { device: device.into(), send, queued: queued.clone(), stale: false, close };
        self.all().insert(id, client);
        Inbox { id, messages, queued, close: closed }
    }

    pub fn remove(&self, id: u64) {
        self.all().remove(&id);
    }

    pub fn len(&self) -> usize {
        self.all().len()
    }

    pub fn is_empty(&self) -> bool {
        self.all().is_empty()
    }

    pub fn broadcast(&self, text: &str) {
        self.all().values_mut().for_each(|c| c.push(text));
    }

    pub fn send(&self, id: u64, text: &str) {
        if let Some(client) = self.all().get_mut(&id) {
            client.push(text);
        }
    }

    /// Corta na hora as conexões de um aparelho: nada que esteja na fila sai depois disto.
    pub fn close_device(&self, device: &str, code: u16) {
        self.all().retain(|_, client| {
            if client.device != device {
                return true;
            }
            let _ = client.close.send(code);
            false
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_phone_drops_events_and_is_told_to_reload() {
        let clients = Clients::default();
        let mut inbox = clients.add("d");
        let big = "x".repeat(MAX_QUEUED + 1);
        clients.broadcast(&big);
        clients.broadcast("perdido");
        assert_eq!(inbox.messages.try_recv().unwrap().len(), big.len());
        assert!(inbox.messages.try_recv().is_err());
        inbox.queued.store(0, Ordering::SeqCst);
        clients.broadcast("novo");
        assert_eq!(inbox.messages.try_recv().unwrap(), RESYNC);
        assert_eq!(inbox.messages.try_recv().unwrap(), "novo");
    }
}
