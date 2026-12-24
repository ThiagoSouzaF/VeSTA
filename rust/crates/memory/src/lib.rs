//! A memória compartilhada: o servidor `ai-memory` local, as notas e o perfil, o que vai junto de cada mensagem, as
//! conversas como sessões no servidor e a consolidação por uma IA escolhida. Veja `vesta_contract::memory`.

mod client;
mod consolidate;
mod consolidator;
mod handoff;
mod lock;
mod notes;
mod protocol;
mod recall;
mod schedule;
mod server;
mod sessions;
mod spool;
mod text;

#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests;

use std::{
    future::Future,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::Result;
use serde::{Serialize, de::DeserializeOwned};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
};
use vesta_contract::{
    Event, Request, chat::ChatHead, event::Domain, memory::*, project::Project, settings::Settings,
};
use vesta_hub::Hub;
use vesta_store::Store;

use crate::{client::Client, server::Server, sessions::Job};

struct Memory {
    hub: Hub,
    store: Store,
    client: Client,
    /// Protege o ler-mudar-gravar dos registros que mais de uma tarefa usa.
    records: Mutex<()>,
    jobs: mpsc::UnboundedSender<Job>,
    session_error: Mutex<Option<String>>,
    /// A consolidação em andamento.
    consolidating: tokio::sync::Mutex<Option<JoinHandle<()>>>,
}

impl Memory {
    fn record<T: DeserializeOwned + Default>(&self, key: &str) -> Result<T> {
        Ok(self.store.record(key)?.unwrap_or_default())
    }

    fn update<T: DeserializeOwned + Serialize + Default, R>(
        &self,
        key: &str,
        change: impl FnOnce(&mut T) -> R,
    ) -> Result<R> {
        let _guard = self.records.lock().unwrap_or_else(|p| p.into_inner());
        let mut value: T = self.record(key)?;
        let out = change(&mut value);
        self.store.save_record(key, &value)?;
        Ok(out)
    }

    fn settings(&self) -> Result<Settings> {
        self.record("settings")
    }

    /// A memória vale para este chat.
    fn enabled(&self, chat: &ChatHead) -> Result<bool> {
        Ok(chat.memory && self.settings()?.memory_enabled)
    }

    fn project(&self, id: Option<&str>) -> Result<Option<Project>> {
        match id {
            Some(id) => self.store.doc("projects", id),
            None => Ok(None),
        }
    }

    fn changed(&self) {
        self.hub.emit(Event::Changed(Domain::Memory));
    }
}

/// Liga a memória ao hub. O servidor só sobe quando alguém precisa dele; `runtime_exe` é o `ai-memory.exe`.
pub fn mount(hub: &Hub, store: &Store, data_dir: &Path, runtime_exe: PathBuf) {
    let server = Server::new(runtime_exe, data_dir.join("memory"));
    let client = Client::new(server).expect("o cliente HTTP local não depende de nada externo");
    let idle = std::env::var("VESTA_MEMORY_IDLE_MS").ok().and_then(|v| v.parse().ok()).filter(|ms| *ms > 0);
    start(hub, store, client, idle.map_or(sessions::IDLE, Duration::from_millis));
}

fn on<R, F, Fut>(memory: &Arc<Memory>, handler: F)
where
    R: Request,
    F: Fn(Arc<Memory>, R) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<R::Reply>> + Send + 'static,
{
    let owner = memory.clone();
    memory.hub.serve(move |request| handler(owner.clone(), request));
}

fn start(hub: &Hub, store: &Store, client: Client, idle: Duration) -> Arc<Memory> {
    let (jobs, queue) = mpsc::unbounded_channel();
    let memory = Arc::new(Memory {
        hub: hub.clone(),
        store: store.clone(),
        client,
        records: Default::default(),
        jobs,
        session_error: Default::default(),
        consolidating: Default::default(),
    });
    serve(&memory);
    // O que a execução anterior deixou aberto é fechado em segundo plano.
    if memory.settings().is_ok_and(|s| s.memory_enabled) {
        let _ = memory.jobs.send(Job::Recover);
    }
    let worker = hub.spawn(sessions::worker(memory.clone(), queue, idle));
    if let Err(e) = consolidator::recover(&memory) {
        memory.fail(&e);
    }
    let clock = hub.spawn(consolidator::clock(memory.clone()));
    let owner = memory.clone();
    hub.on_stop(move || async move {
        clock.abort();
        if let Some(run) = owner.consolidating.lock().await.take() {
            run.abort();
        }
        // O que já foi pedido ainda tenta chegar ao servidor, sem segurar o fechamento.
        let (done, flushed) = oneshot::channel();
        let _ = owner.jobs.send(Job::Flush(done));
        let _ = tokio::time::timeout(Duration::from_secs(3), flushed).await;
        worker.abort();
        owner.client.server.stop().await;
    });
    memory
}

fn serve(memory: &Arc<Memory>) {
    on(memory, |m, _: MemoryStatus| async move { recall::status(&m).await });
    on(memory, |m, r: MemoryContext| async move { recall::context(&m, r).await });
    on(memory, |m, r: MemoryEndpoint| async move { recall::endpoint(&m, &r.chat).await });
    on(memory, |m, r: SearchMemory| async move { recall::query(&m, &r.query, r.project.as_deref()).await });

    on(memory, |m, r: Notes| async move { notes::list(&m, r) });
    on(memory, |m, r: ReadNote| async move { notes::read(&m, &r.0) });
    on(memory, |m, r: SaveNote| async move { notes::save(&m, r).await });
    on(memory, |m, r: DeleteNote| async move { notes::delete(&m, &r.0).await });
    on(memory, |m, _: Profile| async move { notes::profile(&m).await });
    on(memory, |m, r: SaveProfile| async move { notes::save_profile(&m, r).await });
    on(memory, |m, r: DeleteProfile| async move { notes::delete_profile(&m, &r.0).await });

    on(memory, |m, r: MemoryTurnStarted| async move { m.queue(Job::Started { chat: r.chat, text: r.text }) });
    on(memory, |m, r: MemoryTurnEnded| async move { m.queue(Job::Ended { chat: r.chat, reply: r.reply }) });
    on(memory, |m, r: MemoryHandoff| async move { m.queue(Job::Handoff { chat: r.chat, from: r.from }) });
    on(memory, |m, r: ForgetChatMemory| async move { m.queue(Job::Forget(r.chat)) });

    on(memory, |m, _: GetConsolidation| async move { consolidator::get(&m) });
    on(memory, |m, r: SetConsolidation| async move { consolidator::set(&m, r) });
    on(memory, |m, _: RunConsolidation| async move { consolidator::run_now(&m).await });
}
