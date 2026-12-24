//! O executor de agents: o que roda quando o Agendador do Windows chama `vesta.exe --vesta-agent` com o VeSTA fechado,
//! e as funções que o app usa para instalar um agent neste PC. Usa a pasta e os pacotes do app antigo, cujo executor
//! em Node continua valendo numa VPS.

mod ai;
mod cli;
mod execute;
mod folder;
mod install;
mod package;
mod records;
mod scheduler;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

pub use ai::{Starter, Usage};
pub use cli::main;
pub use folder::Runner;
pub use package::{FORMAT, Package, package_hash};
pub use records::{Brief, Install, Installed, Listed, PlaceRun, Running};

/// `VESTA_AGENTS_HOME`, ou `%LOCALAPPDATA%\VeSTA\agents` (`~/.vesta-agents` fora do Windows).
pub fn default_home() -> PathBuf {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(home) = var("VESTA_AGENTS_HOME") {
        return home;
    }
    match var("LOCALAPPDATA") {
        Some(local) => local.join("VeSTA").join("agents"),
        None => var("HOME").unwrap_or_default().join(".vesta-agents"),
    }
}
