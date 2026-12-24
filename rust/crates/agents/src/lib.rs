//! O serviço dos agents (Agent Mode): guarda o diário de cada um, acorda no horário e roda cada execução num chat
//! próprio. As regras (agenda, veredito, lições) são do contrato; o executor com o app fechado é o `vesta-runner`.

mod clock;
mod refine;
mod run;
#[cfg(test)]
mod tests;

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context, Result, bail};
use serde_json::Value;
use tokio::sync::Notify;
use vesta_contract::{
    Event, Request,
    agents::*,
    event::Domain,
    new_id,
    places::{ImportPlaceRun, SetAgentPlace},
};
use vesta_hub::Hub;
use vesta_store::Store;

const KIND: &str = "agents";

/// O relógio de parede; nos testes, o tempo do tokio.
type Now = Arc<dyn Fn() -> i64 + Send + Sync>;

struct Ctx {
    hub: Hub,
    store: Store,
    /// Onde trabalham os agents sem projeto.
    workspace: PathBuf,
    /// Onde as cópias da conferência são feitas.
    temp: PathBuf,
    now: Now,
    /// Uma mudança no diário por vez: é o que impede duas execuções do mesmo agent.
    disk: Mutex<()>,
    /// Acorda o relógio quando um horário pode ter mudado.
    wake: Notify,
    closing: AtomicBool,
}

impl Ctx {
    fn lock(&self) -> MutexGuard<'_, ()> {
        // O pânico de um pedido não deixa o banco pela metade.
        self.disk.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn now(&self) -> i64 {
        (self.now)()
    }

    /// Todos, o mais novo primeiro. Um item ilegível fica no banco como está e de fora da lista.
    fn all(&self) -> Result<Vec<Agent>> {
        let items: Vec<Value> = self.store.docs(KIND)?;
        let mut agents: Vec<Agent> = items
            .into_iter()
            .filter_map(|item| {
                serde_json::from_value(item).map_err(|e| eprintln!("Agent ilegível: {e}")).ok()
            })
            .collect();
        agents.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        Ok(agents)
    }

    fn load(&self, id: &str) -> Result<Agent> {
        self.store.doc(KIND, id)?.context("Agent não encontrado")
    }

    fn save(&self, agent: &Agent) -> Result<()> {
        self.store.save_doc(KIND, &agent.id, agent)
    }

    fn changed(&self) {
        self.hub.emit(Event::Changed(Domain::Agents));
        self.wake.notify_one();
    }

    /// Lê, muda e grava um agent sem que outro pedido entre no meio.
    fn edit(&self, id: &str, change: impl FnOnce(&mut Agent, i64) -> Result<()>) -> Result<Agent> {
        let _disk = self.lock();
        let mut agent = self.load(id)?;
        change(&mut agent, self.now())?;
        self.save(&agent)?;
        self.changed();
        Ok(agent)
    }

    fn create_or_update(&self, SaveAgent { id, input }: SaveAgent) -> Result<Agent> {
        if let Some(id) = id {
            return self.edit(&id, |a, now| a.apply(input, now));
        }
        let now = self.now();
        let mut agent = Agent { id: new_id(), created_at: now, ..Default::default() };
        agent.apply(input, now)?;
        let _disk = self.lock();
        self.save(&agent)?;
        self.changed();
        Ok(agent)
    }

    fn delete(&self, id: &str) -> Result<()> {
        let _disk = self.lock();
        let agent = self.load(id)?;
        if agent.is_running() {
            bail!("Espere o agent terminar ou pare a execução antes de apagar");
        }
        if agent.installed_somewhere() {
            bail!("Remova o agent dos lugares em que ele roda com o VeSTA fechado antes de apagar");
        }
        self.store.delete_doc(KIND, id)?;
        // Os chats das execuções voltam para Conversas: nada fica sem como abrir.
        for mut chat in self.store.chats()? {
            if chat.extra.get("agentId").and_then(Value::as_str) == Some(id) {
                chat.extra.remove("agentId");
                self.store.save_chat(&chat)?;
                self.hub.emit(Event::ChatChanged(chat));
            }
        }
        self.changed();
        Ok(())
    }

    fn see_all(&self) -> Result<()> {
        let _disk = self.lock();
        for mut agent in self.all()?.into_iter().filter(|a| a.unseen > 0) {
            agent.unseen = 0;
            self.save(&agent)?;
        }
        self.changed();
        Ok(())
    }
}

fn serve<R: Request>(ctx: &Arc<Ctx>, handler: fn(&Ctx, R) -> Result<R::Reply>) {
    let c = ctx.clone();
    ctx.hub.serve(move |request: R| {
        let c = c.clone();
        async move { handler(&c, request) }
    });
}

/// Monte depois do serviço de chat: ao fechar, este para primeiro e não toma a interrupção por um pedido da pessoa.
pub fn mount(hub: &Hub, store: &Store, data_dir: &Path) -> Result<()> {
    let temp = std::env::temp_dir();
    mount_with(hub, store, data_dir, temp, Arc::new(vesta_contract::now))
}

fn mount_with(hub: &Hub, store: &Store, data_dir: &Path, temp: PathBuf, now: Now) -> Result<()> {
    let ctx = Arc::new(Ctx {
        hub: hub.clone(),
        store: store.clone(),
        workspace: data_dir.join("workspace"),
        temp,
        now,
        disk: Mutex::default(),
        wake: Notify::new(),
        closing: AtomicBool::new(false),
    });
    let missed = clock::recover(&ctx)?;

    serve(&ctx, |c, _: Agents| c.all());
    serve(&ctx, |c, r| c.create_or_update(r));
    serve(&ctx, |c, r: ToggleAgent| {
        c.edit(&r.id, |a, now| {
            a.enabled = r.enabled;
            a.reschedule(now);
            Ok(())
        })
    });
    serve(&ctx, |c, DeleteAgent(id)| c.delete(&id));
    serve(&ctx, |c, _: SeeAgents| c.see_all());
    serve(&ctx, |c, r: EditLesson| c.edit(&r.id, |a, now| a.edit_lesson(r.action, now)));
    serve(&ctx, |c, r: AnswerSuggestion| {
        c.edit(&r.id, |a, now| {
            a.answer_suggestion(r.accept, now);
            Ok(())
        })
    });
    serve(&ctx, |c, r: AnswerCriteria| {
        c.edit(&r.id, |a, now| {
            a.answer_criteria(r.accept, now);
            Ok(())
        })
    });
    serve(&ctx, |c, r: SetAgentPlace| {
        c.edit(&r.agent, |a, now| {
            match r.install {
                Some(install) => drop(a.places.insert(r.place, install)),
                None => drop(a.places.shift_remove(&r.place)),
            }
            // De volta ao relógio do app, o horário conta de agora, sem rodar o que ficou para trás.
            if !a.installed_somewhere() {
                a.reschedule(now);
            }
            Ok(())
        })
        .map(drop)
    });
    serve(&ctx, |c, r: ImportPlaceRun| {
        c.edit(&r.agent, |a, now| {
            a.import_run(r.run, &r.place, now);
            Ok(())
        })
        .map(drop)
    });
    refine::serve(&ctx);
    let c = ctx.clone();
    hub.serve(move |RunAgent(id)| {
        let c = c.clone();
        async move {
            if c.load(&id)?.installed_somewhere() {
                bail!("Este agent está instalado para rodar com o VeSTA fechado: rode por lá");
            }
            run::start(&c, &id, Trigger::Manual).await
        }
    });

    let temp = ctx.temp.clone();
    hub.spawn(async move { tokio::task::spawn_blocking(move || vesta_copy::remove_stale(&temp)).await });
    let clock = hub.spawn(clock::run(ctx.clone(), missed));
    let follower = hub.spawn(clock::follow_chats(ctx.clone(), hub.listen()));
    hub.on_stop(move || async move {
        ctx.closing.store(true, Ordering::SeqCst);
        clock.abort();
        follower.abort();
    });
    Ok(())
}
