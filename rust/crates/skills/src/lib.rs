//! Skills e Skill Systems: a biblioteca que todas as IAs usam, a importação com revisão, a saúde de cada skill e os
//! sistemas com orçamento. Nada importado é executado, e nada é gravado fora das pastas do VeSTA.

mod adapt;
mod bundled;
mod chat;
mod disk;
mod format;
mod github;
mod health;
mod import;
mod library;
mod native;
mod proposals;
mod sources;
mod systems;
#[cfg(test)]
mod tests;

use std::{
    future::Future,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use anyhow::Result;
use tokio::sync::Semaphore;
use vesta_contract::{Event, Request, event::Domain, skills::*};
use vesta_hub::Hub;
use vesta_store::Store;

pub use systems::judge::judge_cli;

const NATIVE_TTL: Duration = Duration::from_secs(60);

/// O que fica fora dos dados do VeSTA: nos testes são pastas temporárias e uma rede falsa.
struct Outside {
    homes: native::Homes,
    temp: PathBuf,
    net: Arc<dyn github::Net>,
}

impl Outside {
    fn real() -> Self {
        let user = PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default());
        let home =
            |var: &str, folder: &str| std::env::var_os(var).map_or_else(|| user.join(folder), PathBuf::from);
        Self {
            homes: native::Homes {
                claude: home("CLAUDE_CONFIG_DIR", ".claude"),
                codex: home("CODEX_HOME", ".codex"),
            },
            temp: std::env::temp_dir(),
            net: Arc::new(github::Web::new()),
        }
    }
}

struct Ctx {
    hub: Hub,
    store: Store,
    library: library::Library,
    systems: systems::library::SystemLibrary,
    bundled: PathBuf,
    homes: native::Homes,
    temp: PathBuf,
    net: Arc<dyn github::Net>,
    /// Uma mudança nas bibliotecas por vez.
    disk: Mutex<()>,
    imports: Mutex<import::Imports>,
    system_scans: Mutex<systems::engine::Scans>,
    native: Mutex<Option<(Instant, Vec<NativeSkill>)>>,
    slots: Arc<Semaphore>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Um pânico não deixa esses dados pela metade: seguir é melhor que travar o serviço.
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Ctx {
    fn lock_disk(&self) -> MutexGuard<'_, ()> {
        locked(&self.disk)
    }

    fn imports(&self) -> MutexGuard<'_, import::Imports> {
        locked(&self.imports)
    }

    fn changed(&self, domain: Domain) {
        self.hub.emit(Event::Changed(domain));
    }

    /// As skills das IAs, lidas no máximo uma vez por minuto (as pastas de plugins são grandes).
    fn native(&self) -> Vec<NativeSkill> {
        let mut cache = locked(&self.native);
        if let Some((at, list)) = cache.as_ref()
            && at.elapsed() < NATIVE_TTL
        {
            return list.clone();
        }
        let projects: Vec<serde_json::Value> = self.store.docs("projects").unwrap_or_default();
        let projects: Vec<(String, PathBuf)> = projects
            .iter()
            .filter_map(|p| Some((p["name"].as_str().unwrap_or_default().into(), p["path"].as_str()?.into())))
            .collect();
        let list = native::scan(&self.homes, &projects);
        *cache = Some((Instant::now(), list.clone()));
        list
    }
}

/// Atende um pedido fora das threads do runtime (tudo aqui lê ou grava disco).
fn on<R: Request>(ctx: &Arc<Ctx>, handler: fn(&Arc<Ctx>, R) -> Result<R::Reply>) {
    let c = ctx.clone();
    ctx.hub.serve(move |request: R| {
        let c = c.clone();
        async move { tokio::task::spawn_blocking(move || handler(&c, request)).await? }
    });
}

fn on_async<R: Request, F>(ctx: &Arc<Ctx>, handler: fn(Arc<Ctx>, R) -> F)
where
    F: Future<Output = Result<R::Reply>> + Send + 'static,
{
    let c = ctx.clone();
    ctx.hub.serve(move |request: R| handler(c.clone(), request));
}

/// `bundled_dir` tem `skills/` e `systems/` com o que vem com o VeSTA.
pub fn mount(hub: &Hub, store: &Store, data_dir: &Path, bundled_dir: &Path) {
    mount_with(hub, store, data_dir, bundled_dir, Outside::real());
}

fn mount_with(hub: &Hub, store: &Store, data_dir: &Path, bundled_dir: &Path, outside: Outside) {
    let ctx = Arc::new(Ctx {
        hub: hub.clone(),
        store: store.clone(),
        library: library::Library { root: data_dir.join("skills") },
        systems: systems::library::SystemLibrary { root: data_dir.join("systems") },
        bundled: bundled_dir.to_owned(),
        homes: outside.homes,
        temp: outside.temp,
        net: outside.net,
        disk: Mutex::default(),
        imports: Mutex::default(),
        system_scans: Mutex::default(),
        native: Mutex::default(),
        slots: Arc::new(Semaphore::new(import::MAX_PARALLEL)),
    });
    // O que vem com o VeSTA nunca impede o app de abrir.
    if let Err(e) = bundled::seed(&ctx.library, store, &bundled_dir.join("skills")) {
        eprintln!("Skills do VeSTA não instaladas: {e:#}");
    }
    systems::runtime::start(&ctx);
    serve_skills(&ctx);
    proposals::serve(&ctx);
    systems::serve(&ctx);
}

fn serve_skills(ctx: &Arc<Ctx>) {
    on(ctx, |c, _: Skills| Ok(SkillsOverview { skills: c.library.list(), drafts: import::drafts(c) }));
    on(ctx, |c, ReadSkill(name)| c.library.read(&name));
    on(ctx, |c, r: ReadSkillFile| c.library.read_file(&r.name, &r.path));
    on(ctx, |c, r: UpdateSkill| {
        let _disk = c.lock_disk();
        let meta = c.library.update(&r.name, r.enabled, r.mode, r.text.as_deref())?;
        c.changed(Domain::Skills);
        Ok(meta)
    });
    on(ctx, |c, DeleteSkill(name)| {
        let _disk = c.lock_disk();
        c.library.remove(&name)?;
        c.changed(Domain::Skills);
        Ok(())
    });
    on(ctx, |c, _: NativeSkills| {
        let mut list = c.native();
        list.iter_mut().for_each(|s| s.in_vesta = c.library.get(&s.name).is_some());
        Ok(list)
    });
    on(ctx, |c, r: FindSkill| Ok(native::find(&r.query, &r.ai, &c.library, &c.native())));
    on(ctx, |c, SkillHealth(name)| {
        let detail = c.library.read(&name)?;
        let files: Vec<(String, String)> = detail
            .files
            .iter()
            .filter_map(|f| Some((f.path.clone(), c.library.read_file(&name, &f.path).ok()?)))
            .collect();
        let others: Vec<(String, String)> =
            c.library.list().into_iter().map(|s| (s.name, s.description)).collect();
        Ok(health::check(&name, &detail.text, &files, &others))
    });
    on_async(ctx, import::scan);
    on_async(ctx, import::keep);
    on_async(ctx, import::adapt_all);
    on(ctx, import::redo);
    on(ctx, |c, r| import::read(c, r));
    on(ctx, |c, r| import::update(c, r));
    on(ctx, |c, r| import::save(c, r));
    on(ctx, |c, r| import::discard(c, r));
    on(ctx, |c, r| chat::expand(c, r));
    on(ctx, |c, r| chat::brief(c, r));
}
