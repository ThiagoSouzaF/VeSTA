//! O refino de skills e agents: o chat em que a pessoa conversa sobre uma melhoria, o teste da proposta e a revisão
//! automática. As propostas e versões ficam com quem é dono delas (skills e agents); aqui só se decide o que pedir.

mod auto;
mod brief;
mod engine;
mod evidence;
mod prompts;
#[cfg(test)]
mod tests;
mod trial;

use std::{
    collections::HashSet,
    future::Future,
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
};

use anyhow::{Context, Result};
use tokio::sync::Notify;
use vesta_contract::{
    Request,
    agents::{Agent, Agents},
    ai::{Connections, Provider},
    chat::ChatHead,
    refine::*,
    skills::{ReadSkill, SkillDetail},
};
use vesta_hub::Hub;
use vesta_store::Store;

/// O relógio de parede; nos testes, um de mentira.
type Now = Arc<dyn Fn() -> i64 + Send + Sync>;

struct Ctx {
    hub: Hub,
    store: Store,
    now: Now,
    /// Skills com teste em andamento.
    testing: Mutex<HashSet<String>>,
    /// A revisão automática em andamento (há no máximo uma).
    reviewing: Mutex<Option<tokio::task::AbortHandle>>,
    /// Uma mudança no registro do refino automático por vez.
    record: Mutex<()>,
    /// Acorda o relógio quando a agenda muda ou uma revisão acaba.
    wake: Notify,
    /// Dois cliques não abrem dois chats de refino.
    opening: tokio::sync::Mutex<()>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Um pânico não deixa esses dados pela metade.
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Ctx {
    fn now(&self) -> i64 {
        (self.now)()
    }

    async fn skill(&self, name: &str) -> Result<SkillDetail> {
        self.hub.ask(ReadSkill(name.into())).await
    }

    async fn agent(&self, id: &str) -> Result<Agent> {
        let agents = self.hub.ask(Agents).await?;
        agents.into_iter().find(|a| a.id == id).context("Agent não encontrado")
    }

    async fn installed(&self) -> Result<Vec<Provider>> {
        let found = self.hub.ask(Connections::default()).await?;
        Ok(found.into_iter().filter(|c| c.exe.is_some()).map(|c| c.provider).collect())
    }
}

/// O alvo que um chat de refino guarda.
fn target_of(chat: &ChatHead) -> Option<Target> {
    serde_json::from_value(chat.extra.get("refine")?.clone()).ok()
}

/// Um chat escondido (revisão automática), que ninguém abre.
fn is_run(chat: &ChatHead) -> bool {
    chat.extra.get("refineRun").is_some_and(|v| v == true)
}

fn serve<R: Request, F>(ctx: &Arc<Ctx>, handler: fn(Arc<Ctx>, R) -> F)
where
    F: Future<Output = Result<R::Reply>> + Send + 'static,
{
    let c = ctx.clone();
    ctx.hub.serve(move |request: R| handler(c.clone(), request));
}

/// Monte depois das conversas: ao fechar, a revisão em andamento para antes de os turnos serem interrompidos.
/// Os dados ficam todos no `store` e nas bibliotecas; `_data_dir` segue a assinatura dos outros serviços.
pub fn mount(hub: &Hub, store: &Store, _data_dir: &Path) -> Result<()> {
    mount_with(hub, store, Arc::new(vesta_contract::now))
}

fn mount_with(hub: &Hub, store: &Store, now: Now) -> Result<()> {
    let ctx = Arc::new(Ctx {
        hub: hub.clone(),
        store: store.clone(),
        now,
        testing: Mutex::default(),
        reviewing: Mutex::default(),
        record: Mutex::default(),
        wake: Notify::new(),
        opening: tokio::sync::Mutex::default(),
    });
    // Os chats escondidos de uma revisão que o app fechou no meio.
    for chat in store.chats()?.iter().filter(|c| is_run(c) && target_of(c).is_some()) {
        store.delete_chat(&chat.id)?;
    }
    auto::recover(&ctx)?;

    engine::serve_all(&ctx);
    trial::serve_all(&ctx);
    auto::serve_all(&ctx);

    hub.spawn(trial::recover(ctx.clone()));
    let clock = hub.spawn(auto::clock(ctx.clone()));
    hub.on_stop(move || async move {
        clock.abort();
        if let Some(review) = locked(&ctx.reviewing).take() {
            review.abort();
        }
    });
    Ok(())
}
