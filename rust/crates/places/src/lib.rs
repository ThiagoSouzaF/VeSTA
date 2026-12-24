//! Onde rodam: os lugares em que os agents rodam com o VeSTA fechado, este PC (a pasta de agents e o Agendador) e cada
//! VPS alcançada por SSH (a mesma pasta lá, com o executor em Node). O diário é do serviço dos agents: o que volta de
//! um lugar chega a ele por pedido.

mod change;
mod connect;
mod package;
mod pc;
mod remote;
mod runner_files;
mod saved;
mod ssh;
mod sync;
#[cfg(test)]
mod tests;
mod view;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Result, bail};
use vesta_contract::{Event, Request, event::Domain, places::*};
use vesta_hub::Hub;
use vesta_runner::Runner;
use vesta_store::Store;

/// De quanto em quanto tempo este PC é lido e as VPS são conferidas.
const TICK: Duration = Duration::from_secs(20);

/// O que os testes trocam.
struct Config {
    pc_home: PathBuf,
    /// Como o Agendador e o "Rodar agora" chamam o executor deste PC.
    launcher: (PathBuf, Vec<String>),
    ssh: ssh::Ssh,
}

struct Ctx {
    hub: Hub,
    store: Store,
    pc: Runner,
    launcher: (PathBuf, Vec<String>),
    ssh: ssh::Ssh,
    /// Uma mudança no registro de um lugar por vez.
    disk: Mutex<()>,
    /// Uma leitura ou instalação por lugar: uma VPS lenta não segura as outras.
    busy: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl Ctx {
    fn turn_of(&self, place: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut busy = self.busy.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        busy.entry(place.to_owned()).or_default().clone()
    }

    fn changed(&self) {
        self.hub.emit(Event::Changed(Domain::Places));
    }
}

fn serve<R, Fut>(ctx: &Arc<Ctx>, handler: fn(Arc<Ctx>, R) -> Fut)
where
    R: Request,
    Fut: Future<Output = Result<R::Reply>> + Send + 'static,
{
    let c = ctx.clone();
    ctx.hub.serve(move |request: R| handler(c.clone(), request));
}

/// Monte depois dos agents: é deles o diário que recebe as execuções.
pub fn mount(hub: &Hub, store: &Store, data_dir: &Path) -> Result<()> {
    // Uma pasta de dados de teste não pode mexer nos agents instalados de verdade.
    let isolated = std::env::var_os("VESTA_DATA_DIR").is_some();
    let pc_home = match std::env::var_os("VESTA_AGENTS_HOME") {
        None if isolated => data_dir.join("agents"),
        _ => vesta_runner::default_home(),
    };
    let launcher = (std::env::current_exe()?, vec!["--vesta-agent".to_owned()]);
    mount_with(hub, store, Config { pc_home, launcher, ssh: ssh::Ssh::system()? })
}

fn mount_with(hub: &Hub, store: &Store, config: Config) -> Result<()> {
    let ctx = Arc::new(Ctx {
        hub: hub.clone(),
        store: store.clone(),
        pc: Runner::new(config.pc_home),
        launcher: config.launcher,
        ssh: config.ssh,
        disk: Mutex::default(),
        busy: Mutex::default(),
    });

    serve(&ctx, |c, _: Places| async move {
        sync::pc(&c).await;
        sync::due(&c)?;
        view::all(&c).await
    });
    serve(&ctx, |c, r: ConnectPlace| async move { connect::connect(&c, r).await });
    serve(&ctx, |c, RefreshPlace(id)| async move { change::refresh(&c, &id).await });
    serve(&ctx, |c, ForgetPlace(id)| async move { change::forget(&c, &id).await });
    serve(&ctx, |c, r: InstallAgents| async move { change::install(&c, r).await });
    serve(&ctx, |c, r: UpdateInstall| async move { change::update(&c, r).await });
    serve(&ctx, |c, r: RemoveInstall| async move { change::remove(&c, r).await });
    serve(&ctx, |c, r: RunAtPlace| async move { change::run_now(&c, r).await });
    serve(&ctx, |c, r: PlaceRuns| async move { change::runs(&c, r).await });
    serve(&ctx, |c, UpdateRunner(id)| async move { change::update_runner(&c, &id).await });
    serve(&ctx, |c, UpdateAllInstalls(id)| async move { change::update_all(&c, id).await });
    serve(&ctx, |c, SetPlacesAuto(on)| async move {
        c.set_auto(on)?;
        if on {
            sync::pc(&c).await;
            sync::due(&c)?;
        }
        Ok(())
    });

    serve(&ctx, |c, _: PlaceBriefs| async move { view::briefs(&c) });
    serve(&ctx, |c, StartJob { place, job }| async move {
        let remote = c.remote(&c.vps(&place)?)?;
        c.heard(&place, remote.start_job(&job).await)
    });
    serve(&ctx, |c, PlaceJobs(place)| async move {
        let remote = c.remote(&c.vps(&place)?)?;
        c.heard(&place, remote.jobs().await)
    });
    serve(&ctx, |c, StopJob { place, id }| async move {
        let remote = c.remote(&c.vps(&place)?)?;
        c.heard(&place, remote.stop_job(&id).await)
    });
    serve(&ctx, |c, ClearJob { place, id }| async move {
        let remote = c.remote(&c.vps(&place)?)?;
        c.heard(&place, remote.clear_job(&id).await)
    });

    let c = ctx.clone();
    let clock = hub.spawn(async move {
        let mut every = tokio::time::interval(TICK);
        loop {
            every.tick().await;
            sync::pc(&c).await;
            if let Err(e) = sync::due(&c) {
                eprintln!("Onde rodam: {e:#}");
            }
        }
    });
    hub.on_stop(move || async move { clock.abort() });
    Ok(())
}

/// Os pedidos de equipe são só das VPS: aqui o turno é um chat.
fn not_here(place: &str) -> Result<()> {
    if place == HERE {
        bail!("Este PC roda os agents da equipe pelo chat");
    }
    Ok(())
}
