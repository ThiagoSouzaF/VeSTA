//! Atualiza o VeSTA instalado pelos Releases do GitHub, lidos com o login do `gh` deste computador: o VeSTA não guarda
//! nenhum token.

mod manifest;

use std::{
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use tokio::time::timeout;
use vesta_contract::updates::*;
use vesta_hub::Hub;

const REPO: &str = "ThiagoSouzaF/VeSTA";
const MAX_NOTES: usize = 1500;

/// `version`: a deste executável.
pub fn mount(hub: &Hub, version: &'static str) {
    hub.serve(move |_: CheckUpdate| check(version));
    hub.serve(|InstallUpdate(release)| install(release));
}

#[derive(Deserialize)]
struct Published {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
}

async fn check(current: &str) -> Result<UpdateCheck> {
    if install_dir().is_none() {
        let why = "A atualização só funciona na versão instalada.";
        return Ok(UpdateCheck::Unavailable(why.into()));
    }
    let latest = format!("repos/{REPO}/releases/latest");
    let text = match gh(&["api", &latest], Duration::from_secs(20)).await {
        Ok(text) => text,
        Err(error) => return Ok(UpdateCheck::Unavailable(format!("{error:#}"))),
    };
    read(serde_json::from_str(&text).context("O GitHub respondeu algo inesperado")?, current)
}

fn read(published: Published, current: &str) -> Result<UpdateCheck> {
    let version = published.tag_name.trim_start_matches('v').to_owned();
    if !manifest::newer(&version, current) {
        return Ok(UpdateCheck::Current);
    }
    let has = |ok: fn(&str) -> bool| published.assets.iter().any(|a| ok(&a.name));
    if !has(|name| name == manifest::FILE) || !has(manifest::is_setup) {
        return Ok(UpdateCheck::Unavailable("A versão publicada não tem instalador".into()));
    }
    let notes = published.body.unwrap_or_default().chars().take(MAX_NOTES).collect();
    Ok(UpdateCheck::Available(Release { version, tag: published.tag_name, notes }))
}

async fn install(release: Release) -> Result<()> {
    let target = install_dir().context("A atualização só funciona na versão instalada.")?;
    // O instalador roda depois que o VeSTA fecha: a pasta não pode sumir com ele.
    let dir = tempfile::Builder::new().prefix("vesta-update-").tempdir()?.keep();
    let setup = match download(&release, &dir).await {
        Ok(setup) => setup,
        Err(error) => {
            let _ = fs::remove_dir_all(&dir);
            return Err(error);
        }
    };
    // O NSIS quer `/D=` por último e sem aspas, por isso a linha vai como está.
    vesta_proc::command(setup)
        .raw_arg(format!("/S --updated --force-run /D={}", target.display()))
        .spawn()
        .context("Não deu para abrir o instalador")?;
    Ok(())
}

async fn download(release: &Release, dir: &Path) -> Result<PathBuf> {
    fetch(release, dir, manifest::FILE, Duration::from_secs(60)).await?;
    let manifest = manifest::read(&fs::read_to_string(dir.join(manifest::FILE))?)?;
    if manifest.version != release.version {
        bail!("O instalador publicado é da versão {}, não da {}", manifest.version, release.version);
    }
    fetch(release, dir, &manifest.path, Duration::from_secs(600)).await?;
    let setup = dir.join(&manifest.path);
    let file = setup.clone();
    tokio::task::spawn_blocking(move || manifest.verify(&file)).await??;
    Ok(setup)
}

async fn fetch(release: &Release, dir: &Path, name: &str, limit: Duration) -> Result<()> {
    let dir = dir.to_string_lossy();
    gh(&["release", "download", &release.tag, "-R", REPO, "-p", name, "-D", &dir, "--clobber"], limit)
        .await?;
    Ok(())
}

async fn gh(args: &[&str], limit: Duration) -> Result<String> {
    let exe = locate_gh().context("Instale o GitHub CLI (gh) e entre na sua conta para atualizar")?;
    let run = vesta_proc::command(exe).args(args).kill_on_drop(true).output();
    let output = timeout(limit, run).await.context("O GitHub demorou demais para responder")??;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        bail!("Não deu para consultar o GitHub: {}", error.lines().next().unwrap_or_default());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn locate_gh() -> Option<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    let known = [("ProgramFiles", "GitHub CLI"), ("LOCALAPPDATA", "Programs/GitHub CLI")]
        .into_iter()
        .filter_map(|(var, folder)| Some(PathBuf::from(env::var_os(var)?).join(folder)));
    env::split_paths(&path).chain(known).map(|dir| dir.join("gh.exe")).find(|exe| exe.is_file())
}

/// A pasta deste VeSTA, se ele foi instalado: só o instalador põe o desinstalador ao lado do executável.
fn install_dir() -> Option<PathBuf> {
    let dir = env::current_exe().ok()?.parent()?.to_owned();
    dir.join("Uninstall VeSTA.exe").is_file().then_some(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_release_with_an_installer_is_offered() {
        let release = |tag: &str, assets: &[&str]| Published {
            tag_name: tag.into(),
            body: Some("novidades".into()),
            assets: assets.iter().map(|name| Asset { name: (*name).into() }).collect(),
        };
        let full = ["latest.yml", "VeSTA-Setup-1.2.0.exe"];
        let found = read(release("v1.2.0", &full), "1.1.9").unwrap();
        assert!(matches!(found, UpdateCheck::Available(r) if r.version == "1.2.0" && r.notes == "novidades"));
        assert_eq!(read(release("v1.2.0", &full), "1.2.0").unwrap(), UpdateCheck::Current);
        let bare = read(release("v1.2.0", &["latest.yml"]), "1.1.9").unwrap();
        assert!(matches!(bare, UpdateCheck::Unavailable(_)));
    }
}
