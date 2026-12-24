//! O serviço das Equipes: guarda cada equipe, acorda os agents quando há algo para eles e cuida das cópias de trabalho.
//! Cada agent tem o próprio chat; entre si eles falam pelas ferramentas `vesta_team_*`, que só mexem no quadro e nas
//! mensagens. Uma mensagem acorda quem a recebe e o fim de um turno libera o agent para o próximo. As regras puras são
//! do contrato.

mod board;
mod git;
mod manage;
mod prompt;
mod remote;
mod run;
mod scenes;
#[cfg(test)]
mod tests;
mod worktrees;

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context as _, Result};
use serde_json::Value;
use tokio::sync::Notify;
use vesta_contract::{Event, Request, event::Domain, new_id, now, redact::redact, teams::*};
use vesta_hub::Hub;
use vesta_store::Store;

const KIND: &str = "teams";
const MAX_MESSAGE: usize = 2000;

struct Ctx {
    hub: Hub,
    store: Store,
    /// Onde ficam as cópias de trabalho dos agents.
    worktrees: PathBuf,
    scenes: PathBuf,
    /// Uma mudança de equipe por vez: ferramentas, pedidos e fins de turno chegam juntos.
    disk: Mutex<()>,
    /// Um comando git de equipe por vez.
    git: tokio::sync::Mutex<()>,
    /// Acorda o revezamento quando alguém pode ter o que fazer.
    wake: Notify,
    closing: AtomicBool,
}

impl Ctx {
    fn lock(&self) -> MutexGuard<'_, ()> {
        // O pânico de um pedido não deixa o banco pela metade.
        self.disk.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Todas, a mais nova primeiro. Uma ilegível fica no banco como está e de fora da lista.
    fn all(&self) -> Result<Vec<Team>> {
        let items: Vec<Value> = self.store.docs(KIND)?;
        let mut teams: Vec<Team> = items
            .into_iter()
            .filter_map(|item| {
                serde_json::from_value(item).map_err(|e| eprintln!("Equipe ilegível: {e}")).ok()
            })
            .collect();
        teams.sort_by_key(|t| std::cmp::Reverse(t.created_at));
        Ok(teams)
    }

    fn load(&self, id: &str) -> Result<Team> {
        self.store.doc(KIND, id)?.context("Equipe não encontrada")
    }

    fn save(&self, team: &Team) -> Result<()> {
        self.store.save_doc(KIND, &team.id, team)?;
        self.hub.emit(Event::Changed(Domain::Teams));
        self.wake.notify_one();
        Ok(())
    }

    /// Lê, muda e grava uma equipe sem que outro pedido entre no meio.
    fn edit<T>(&self, id: &str, change: impl FnOnce(&mut Team) -> Result<T>) -> Result<(Team, T)> {
        let _disk = self.lock();
        let mut team = self.load(id)?;
        let out = change(&mut team)?;
        self.save(&team)?;
        Ok((team, out))
    }

    fn change(&self, id: &str, change: impl FnOnce(&mut Team) -> Result<()>) -> Result<Team> {
        Ok(self.edit(id, change)?.0)
    }
}

/// A hora de um acontecimento na equipe: sempre depois da anterior e da última leitura de cada um, para uma mensagem
/// no mesmo milissegundo não passar por já lida.
fn stamp(team: &Team) -> i64 {
    let read = team.members.iter().map(|m| m.read_at).max().unwrap_or(0);
    let last = team.messages.last().map_or(0, |m| m.at);
    now().max(read.max(last) + 1)
}

fn post(team: &mut Team, from: Option<&str>, to: Option<&str>, kind: MessageKind, text: &str) {
    let at = stamp(team);
    team.messages.push(TeamMessage {
        id: new_id(),
        at,
        from: from.map(Into::into),
        to: to.map(Into::into),
        kind,
        text: redact(text).chars().take(MAX_MESSAGE).collect(),
        ..Default::default()
    });
    let excess = team.messages.len().saturating_sub(MAX_MESSAGES);
    team.messages.drain(..excess);
    team.updated_at = at;
}

/// Um aviso que não acorda ninguém.
fn note(team: &mut Team, from: Option<&str>, text: &str) {
    post(team, from, None, MessageKind::Note, text);
}

/// Um erro resumido e sem segredos, para uma nota no quadro.
fn short(text: &str) -> String {
    redact(text).chars().take(300).collect()
}

fn serve<R, Fut>(ctx: &Arc<Ctx>, handler: fn(Arc<Ctx>, R) -> Fut)
where
    R: Request,
    Fut: Future<Output = Result<R::Reply>> + Send + 'static,
{
    let c = ctx.clone();
    ctx.hub.serve(move |request: R| handler(c.clone(), request));
}

/// Monte depois do serviço de chat: ao fechar, este para primeiro e não toma a interrupção por um pedido da pessoa.
pub fn mount(hub: &Hub, store: &Store, data_dir: &Path) -> Result<()> {
    let ctx = Arc::new(Ctx {
        hub: hub.clone(),
        store: store.clone(),
        worktrees: data_dir.join("teams"),
        scenes: data_dir.join("team-scenes"),
        disk: Mutex::default(),
        git: tokio::sync::Mutex::default(),
        wake: Notify::new(),
        closing: AtomicBool::new(false),
    });
    run::recover(&ctx)?;

    serve(&ctx, |c, _: Teams| async move { c.all() });
    serve(&ctx, |c, r: SaveTeam| async move { manage::save(&c, r).await });
    serve(&ctx, |c, r: PlaceTeamCards| async move { manage::place(&c, r) });
    serve(&ctx, |c, DeleteTeam(id)| async move { manage::delete(&c, &id).await });
    serve(&ctx, |c, StartTeam(id)| async move { run::start(&c, &id).await });
    serve(&ctx, |c, PauseTeam(id)| async move { run::pause(&c, &id) });
    serve(&ctx, |c, StopTeam(id)| async move { run::stop(&c, &id).await });
    serve(&ctx, |c, r: AnswerAsk| async move { manage::answer(&c, r) });
    serve(&ctx, |c, r: SayToMember| async move { manage::say(&c, r) });
    serve(&ctx, |c, r: MergeBranch| async move { manage::merge(&c, r).await });
    serve(&ctx, |c, TeamBranches(id)| async move { manage::branches(&c, &id).await });

    serve(&ctx, |c, r: SetScenePreset| async move { scenes::preset(&c, r) });
    serve(&ctx, |c, r: SaveTeamScene| async move { scenes::save(&c, r) });
    serve(&ctx, |c, r: ToggleTeamVisual| async move { scenes::toggle(&c, r) });
    serve(&ctx, |c, ClearTeamVisual(id)| async move { scenes::clear(&c, &id) });
    serve(&ctx, |c, TeamScene(id)| async move { scenes::read(&c, &id) });

    serve(&ctx, |c, r: TeamBoard| async move { board::show(&c, r) });
    serve(&ctx, |c, r: TeamSend| async move { board::send(&c, r) });
    serve(&ctx, |c, r: TeamNewTask| async move { board::new_task(&c, r) });
    serve(&ctx, |c, r: TeamMoveTask| async move { board::move_task(&c, r) });

    let turns = hub.spawn(run::schedule(ctx.clone()));
    hub.on_stop(move || async move {
        ctx.closing.store(true, Ordering::SeqCst);
        turns.abort();
    });
    Ok(())
}
