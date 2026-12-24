//! A pasta de agents, no mesmo formato do app antigo:
//! `config.json`, `runner/version.json` e `agents/<nome>/` com `agent.json`, `skills/`, `work/`, `runs/` e
//! `running.json` enquanto roda.

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};
use vesta_contract::ai::Provider;

use crate::{
    ai::Starter,
    records::{Brief, Installed, Listed, PlaceRun, Running, read_json, write_json},
    scheduler::{self, Schtasks},
};

const DEFAULT_FOLDER: &str = "VeSTA";

fn valid_slug(slug: &str) -> bool {
    !slug.is_empty() && slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A trava de uma execução: o sistema a solta sozinho se o processo morrer.
pub(crate) fn lock(dir: &Path) -> Option<File> {
    let file =
        File::options().create(true).truncate(false).write(true).open(dir.join("running.lock")).ok()?;
    // Uma consulta pode segurar a trava por um instante: tenta mais algumas vezes.
    for _ in 0..5 {
        if file.try_lock().is_ok() {
            return Some(file);
        }
        thread::sleep(Duration::from_millis(20));
    }
    None
}

pub struct Runner {
    pub home: PathBuf,
    pub(crate) ai: Starter,
    pub(crate) schtasks: Schtasks,
    /// Onde as cópias da conferência são feitas.
    pub(crate) temp: PathBuf,
}

impl Runner {
    pub fn new(home: PathBuf) -> Self {
        Self {
            home,
            ai: std::sync::Arc::new(vesta_ai::start),
            schtasks: scheduler::schtasks(),
            temp: std::env::temp_dir(),
        }
    }

    pub fn config(&self) -> Map<String, Value> {
        read_json(&self.home.join("config.json")).unwrap_or_default()
    }

    /// Só as chaves recebidas mudam.
    pub fn set_config(&self, patch: Map<String, Value>) -> Result<()> {
        let mut config = self.config();
        config.extend(patch);
        write_json(&self.home.join("config.json"), &config)
    }

    /// `windows` ou `none` (só a pedido: testes e quem não é Windows).
    pub(crate) fn scheduler_kind(&self) -> &'static str {
        let chosen = std::env::var("VESTA_AGENT_SCHEDULER")
            .ok()
            .or_else(|| self.config().get("scheduler").and_then(Value::as_str).map(str::to_owned));
        match chosen.as_deref().filter(|c| !c.is_empty()) {
            None if cfg!(windows) => "windows",
            Some("windows") => "windows",
            _ => "none",
        }
    }

    pub(crate) fn task_name(&self, slug: &str) -> String {
        let config = self.config();
        let folder = config.get("taskFolder").and_then(Value::as_str).unwrap_or(DEFAULT_FOLDER);
        format!("\\{folder}\\vesta-agent-{slug}")
    }

    pub(crate) fn ai_exe(&self, provider: Provider) -> Option<PathBuf> {
        let config = self.config();
        let exe = config.get("ais")?.get(provider.id())?.get("exe")?.as_str()?;
        Some(PathBuf::from(exe)).filter(|p| p.is_file())
    }

    pub fn status(&self) -> Value {
        let version: Value = read_json(&self.home.join("runner").join("version.json")).unwrap_or_default();
        let ais: Map<String, Value> =
            Provider::ALL.iter().map(|p| (p.id().into(), self.ai_exe(*p).is_some().into())).collect();
        serde_json::json!({
            "home": self.home,
            "runner": if version.is_null() { Value::Object(Map::new()) } else { version },
            "scheduler": self.scheduler_kind(),
            "ais": ais,
            "agents": self.slugs().len(),
        })
    }

    pub(crate) fn dir(&self, slug: &str) -> Result<PathBuf> {
        if !valid_slug(slug) {
            bail!("Agent inválido: {slug}");
        }
        Ok(self.home.join("agents").join(slug))
    }

    pub(crate) fn agent(&self, slug: &str) -> Result<Installed> {
        read_json(&self.dir(slug)?.join("agent.json"))
            .with_context(|| format!("Agent não instalado aqui: {slug}"))
    }

    pub(crate) fn slugs(&self) -> Vec<String> {
        let mut slugs: Vec<String> = fs::read_dir(self.home.join("agents"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().join("agent.json").is_file())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|s| valid_slug(s))
            .collect();
        slugs.sort();
        slugs
    }

    pub(crate) fn running(&self, slug: &str) -> Option<Running> {
        let dir = self.dir(slug).ok()?;
        if lock(&dir).is_some() {
            return None;
        }
        Some(read_json(&dir.join("running.json")).unwrap_or_default())
    }

    /// Os arquivos de `runs/`, o mais novo primeiro.
    pub(crate) fn run_files(&self, slug: &str) -> Vec<PathBuf> {
        let Ok(dir) = self.dir(slug) else { return Vec::new() };
        let mut files: Vec<PathBuf> = fs::read_dir(dir.join("runs"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .collect();
        files.sort();
        files.reverse();
        files
    }

    pub(crate) fn records(&self, slug: &str, n: usize) -> Vec<PlaceRun> {
        self.run_files(slug).iter().take(n).filter_map(|f| read_json(f)).collect()
    }

    pub fn runs(&self, slug: &str, n: usize) -> Result<Vec<PlaceRun>> {
        self.agent(slug)?;
        Ok(self.records(slug, n))
    }

    pub fn list(&self) -> Vec<Listed> {
        self.slugs()
            .into_iter()
            .filter_map(|slug| {
                let a = self.agent(&slug).ok()?;
                let p = a.package;
                Some(Listed {
                    vesta_id: p.vesta_id,
                    name: p.name,
                    provider: p.provider,
                    model: p.model,
                    mode: p.mode,
                    schedule: p.schedule,
                    hash: p.hash,
                    installed_at: a.installed_at,
                    updated_at: a.updated_at,
                    task: a.task,
                    running: self.running(&slug),
                    last: self.records(&slug, 1).first().map(Brief::from),
                    runs: self.run_files(&slug).len(),
                    slug,
                })
            })
            .collect()
    }
}
