//! O serviço das conversas: guarda os chats e conduz os turnos das IAs.

mod context;
mod export;
mod handoff;
mod manage;
mod oneshot;
mod permissions;
mod settle;
mod turn;

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
};

use anyhow::{Result, bail};
use tokio::sync::mpsc;
use vesta_ai::{Control, Session, Turn};
use vesta_contract::{
    Event,
    chat::*,
    project::{Project, Projects},
};
use vesta_hub::Hub;
use vesta_store::Store;

pub use oneshot::mount as mount_oneshot;
use permissions::Permissions;

/// Quem abre a IA de um turno. No app é [`vesta_ai::start`]; nos testes, uma IA de mentira.
pub type Starter = Arc<dyn Fn(Turn) -> Result<Session> + Send + Sync>;

pub fn mount(hub: &Hub, store: &Store, data_dir: PathBuf, start: Starter) -> Result<()> {
    let workspace = data_dir.join("workspace");
    oneshot::mount(hub, workspace.clone(), start.clone());
    let chats = Arc::new(Chats {
        hub: hub.clone(),
        store: store.clone(),
        workspace,
        start,
        live: Mutex::default(),
        permissions: Permissions::default(),
    });
    chats.recover()?;

    macro_rules! serve {
        ($request:ty, $handler:expr) => {{
            let chats = chats.clone();
            hub.serve(move |request: $request| {
                let chats = chats.clone();
                async move { $handler(&chats, request).await }
            });
        }};
    }
    serve!(vesta_contract::chat::Chats, async |s: &Chats, _| s.store.chats());
    serve!(GetChat, async |s: &Chats, r: GetChat| s.store.chat(&r.0));
    serve!(Messages, async |s: &Chats, r: Messages| s.store.messages(&r.chat, r.before, r.limit));
    serve!(SearchChats, async |s: &Chats, r: SearchChats| s.store.search_chats(&r.0));
    serve!(CreateChat, async |s: &Chats, r| s.create(r).await);
    serve!(UpdateChat, async |s: &Chats, r| s.update(r));
    serve!(SwitchProvider, async |s: &Chats, r| s.switch(r));
    serve!(MoveChat, async |s: &Chats, r| s.move_to(r).await);
    serve!(DeleteChat, async |s: &Chats, r: DeleteChat| s.delete(&r.0));
    serve!(SendMessage, async |s: &Arc<Chats>, r| turn::send(s, r).await);
    serve!(AskChat, async |s: &Arc<Chats>, r| turn::ask(s, r).await);
    serve!(StopChat, async |s: &Chats, r: StopChat| {
        s.stop(&r.0);
        Ok(())
    });
    serve!(AnswerPermission, async |s: &Chats, r: AnswerPermission| s.answer(&r.id, r.decision));
    serve!(Running, async |s: &Chats, _| Ok(s.running()));
    serve!(FollowingChats, async |s: &Chats, _| Ok(s.following()));
    serve!(StopTask, async |s: &Chats, r: StopTask| {
        s.stop_task(&r.chat, r.task);
        Ok(())
    });
    serve!(OpenTerminal, async |s: &Chats, r: OpenTerminal| turn::terminal(s, &r.0).await);
    serve!(ExportChat, async |s: &Chats, r: ExportChat| export::markdown(&s.store, &r.0));

    let closing = chats.clone();
    hub.on_stop(move || async move { closing.close().await });
    Ok(())
}

struct Chats {
    hub: Hub,
    store: Store,
    /// Onde trabalham as conversas sem projeto.
    workspace: PathBuf,
    start: Starter,
    live: Mutex<HashMap<String, Live>>,
    permissions: Permissions,
}

/// A IA que está viva num chat.
struct Live {
    /// `None` enquanto a IA ainda está abrindo.
    control: Option<Control>,
    /// Mensagens para o processo que ficou acompanhando tarefas em segundo plano.
    say: mpsc::UnboundedSender<SendMessage>,
    phase: Phase,
    /// O que ela espera, enquanto a fase é [`Phase::Following`].
    following: Following,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Answering,
    /// O turno acabou, mas o processo espera as tarefas em segundo plano.
    Following,
    Stopping,
}

impl Chats {
    fn live(&self) -> MutexGuard<'_, HashMap<String, Live>> {
        self.live.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn running(&self) -> Vec<String> {
        let live = self.live();
        live.iter().filter(|(_, l)| l.phase != Phase::Following).map(|(id, _)| id.clone()).collect()
    }

    /// As conversas que têm uma IA esperando tarefas em segundo plano.
    fn following(&self) -> Vec<Following> {
        let live = self.live();
        live.values().filter(|l| l.phase == Phase::Following).map(|l| l.following.clone()).collect()
    }

    fn stop_task(&self, chat: &str, task: String) {
        if let Some(Live { control: Some(control), .. }) = self.live().get(chat) {
            control.stop_task(task);
        }
    }

    /// Recusa mexer num chat que está respondendo. `why` completa a frase "Aguarde a resposta terminar para ...".
    fn must_be_idle(&self, chat: &str, why: &str) -> Result<()> {
        if self.live().get(chat).is_some_and(|l| l.phase != Phase::Following) {
            bail!("Aguarde a resposta terminar para {why}");
        }
        self.stop_following(chat);
        Ok(())
    }

    fn stop_following(&self, chat: &str) {
        if let Some(Live { control: Some(control), phase: Phase::Following, .. }) = self.live().get(chat) {
            control.stop_following();
        }
    }

    fn stop(&self, chat: &str) {
        self.permissions.cancel(self, chat, PermissionStatus::Cancelled);
        let mut live = self.live();
        let Some(turn) = live.get_mut(chat) else { return };
        match (&turn.control, turn.phase) {
            (Some(control), Phase::Following) => control.stop_following(),
            (Some(control), _) => {
                control.stop();
                turn.phase = Phase::Stopping;
            }
            (None, _) => turn.phase = Phase::Stopping,
        }
    }

    /// Avisa outro serviço sem esperar: a conversa não depende disso.
    fn tell<R: vesta_contract::Request>(&self, request: R) {
        self.hub.spawn(self.hub.ask(request));
    }

    /// Grava o chat e avisa quem mostra a lista.
    fn save(&self, chat: &ChatHead) -> Result<()> {
        self.store.save_chat(chat)?;
        self.hub.emit(Event::ChatChanged(chat.clone()));
        Ok(())
    }

    async fn project(&self, id: &str) -> Result<Project> {
        let projects = self.hub.ask(Projects).await?;
        match projects.into_iter().find(|p| p.id == id) {
            Some(project) => Ok(project),
            None => bail!("O projeto deste chat não existe mais"),
        }
    }

    /// Fecha as respostas que ficaram pela metade quando o app parou no meio delas.
    fn recover(&self) -> Result<()> {
        for (chat, mut message) in self.store.interrupted()? {
            settle::message(&mut message, TurnStatus::Cancelled, &[]);
            self.store.save_message(&chat, &message)?;
        }
        Ok(())
    }

    /// Ao fechar o app: interrompe os turnos e espera cada um gravar o que tem.
    async fn close(&self) {
        let open: Vec<String> = self.live().keys().cloned().collect();
        for chat in &open {
            self.stop(chat);
        }
        for _ in 0..50 {
            if self.live().is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }
}
