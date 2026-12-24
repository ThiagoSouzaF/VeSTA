//! Onde está o executável de cada IA: o PATH e os lugares em que cada CLI se instala.

use std::{env, fs, path::PathBuf};

use vesta_contract::ai::Provider;

const DEFAULT_NODE_DIR: &str = r"C:\Program Files\nodejs";

fn var_dir(name: &str) -> Option<PathBuf> {
    env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub(crate) fn home() -> PathBuf {
    var_dir("USERPROFILE").unwrap_or_default()
}

fn local_app_data() -> PathBuf {
    var_dir("LOCALAPPDATA").unwrap_or_else(|| home().join(r"AppData\Local"))
}

fn entries(dir: PathBuf) -> Vec<PathBuf> {
    fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect()
}

/// A ordem das versões do Node ("v9" antes de "v22").
fn version_of(path: &std::path::Path) -> Vec<u32> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    name.trim_start_matches('v').split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

/// Pastas do `npm i -g`: o PATH só tem o .cmd; o executável fica dentro do pacote.
fn npm_dirs(path: &[PathBuf]) -> Vec<PathBuf> {
    let node = var_dir("NODE_EXE").and_then(|p| p.parent().map(PathBuf::from));
    let mut dirs = vec![node.unwrap_or_else(|| DEFAULT_NODE_DIR.into())];
    dirs.extend(var_dir("APPDATA").map(|d| d.join("npm")));
    dirs.extend_from_slice(path);
    // Com nvm o pacote pode ser de uma versão do Node que não é a ativa: tenta todas, da mais nova.
    let nvm = var_dir("NVM_HOME").or_else(|| var_dir("APPDATA").map(|d| d.join("nvm")));
    let mut versions = nvm.map(entries).unwrap_or_default();
    versions.retain(|p| version_of(p).first().is_some_and(|major| *major > 0));
    versions.sort_by_key(|p| std::cmp::Reverse(version_of(p)));
    dirs.extend(versions);
    dirs
}

pub(crate) fn locate(provider: Provider) -> Option<PathBuf> {
    if provider == Provider::Drael {
        let dir = local_app_data().join("Drael");
        let node = dir.join(r"node\node.exe");
        return (dir.join("drael.js").is_file() && node.is_file()).then_some(node);
    }
    let exe = format!("{}.exe", provider.id());
    let path: Vec<PathBuf> = env::var_os("PATH").map(|p| env::split_paths(&p).collect()).unwrap_or_default();
    let mut candidates: Vec<PathBuf> = path.iter().map(|dir| dir.join(&exe)).collect();
    candidates.push(home().join(r".local\bin").join(&exe));
    if provider == Provider::OpenCode {
        let package = r"node_modules\opencode-ai\bin\opencode.exe";
        candidates.extend(npm_dirs(&path).into_iter().map(|dir| dir.join(package)));
    }
    if provider == Provider::Codex {
        let mut versions = entries(local_app_data().join(r"OpenAI\Codex\bin"));
        versions.sort();
        candidates.extend(versions.into_iter().rev().map(|dir| dir.join(&exe)));
    }
    candidates.into_iter().find(|p| p.is_file())
}
