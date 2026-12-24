//! De onde um sistema vem: um repositório do GitHub (preso ao commit lido), uma pasta ou um grupo achado nas IAs.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use anyhow::{Context, Result, bail};
use regex::Regex;
use vesta_contract::{skills::Source, systems::Origin};

use super::library::{Package, PackageSkill};
use crate::{disk, github, native, sources};

static ORIGIN_URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\[remote "origin"\][^\[]*?url\s*=\s*(\S+)"#).expect("regex fixa"));

/// Um sistema lido, antes de a pessoa instalar.
#[derive(Clone, Default)]
pub struct Read {
    pub package: Package,
    /// Arquivos deixados de fora, na ordem das skills.
    pub skipped: Vec<usize>,
    pub scripts: Vec<bool>,
}

pub struct Git {
    pub root: PathBuf,
    pub remote: String,
    pub commit: String,
}

/// O checkout git que contém `dir` (até 8 pastas acima), lido dos arquivos, sem rodar o git.
pub fn git_info(dir: &Path) -> Option<Git> {
    let root = dir.ancestors().take(8).find(|d| d.join(".git").exists())?;
    let mut git = root.join(".git");
    // Worktree ou submódulo: ".git" é um arquivo que aponta para a pasta de verdade.
    if git.is_file()
        && let Some(target) = fs::read_to_string(&git).ok()?.trim().strip_prefix("gitdir:")
    {
        git = root.join(target.trim());
    }
    let read = |file: &str| fs::read_to_string(git.join(file)).unwrap_or_default();
    let remote = ORIGIN_URL.captures(&read("config")).map(|c| c[1].to_owned()).unwrap_or_default();
    let head = read("HEAD");
    let head = head.trim();
    let is_sha = |s: &str| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit());
    let commit = match head.strip_prefix("ref:").map(str::trim) {
        // A ref vem de um arquivo: só nomes de dentro de refs/ são seguidos.
        Some(name) if name.starts_with("refs/") && !name.contains("..") => {
            let loose = read(name).trim().to_owned();
            let packed = read("packed-refs");
            let found = packed.lines().find_map(|l| l.strip_suffix(name)?.strip_suffix(' '));
            if loose.is_empty() { found.unwrap_or_default().to_owned() } else { loose }
        }
        _ => head.to_owned(),
    };
    Some(Git {
        root: root.to_owned(),
        remote: remote.strip_suffix(".git").unwrap_or(&remote).to_owned(),
        commit: if is_sha(&commit) { commit } else { String::new() },
    })
}

/// Quantas das outras skills citam esta ("/nome" ou o nome como palavra).
pub fn mentions_of(skills: &[(&str, &str)], name: &str) -> usize {
    let part = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    let cites = |text: &str| {
        text.match_indices(name).any(|(at, _)| {
            !text[..at].chars().next_back().is_some_and(part) && !text[at + name.len()..].starts_with(part)
        })
    };
    skills.iter().filter(|(other, text)| *other != name && cites(text)).count()
}

fn hanging(names: &[&str], root: &str) -> usize {
    let prefix = format!("{root}-");
    names.iter().filter(|n| n.starts_with(&prefix)).count()
}

/// A skill que começa o sistema: a que dá prefixo às outras, senão a mais citada, senão a primeira. `skills`: (nome,
/// texto).
pub fn guess_entry(skills: &[(&str, &str)]) -> String {
    let mut names: Vec<&str> = skills.iter().map(|s| s.0).collect();
    names.sort_unstable();
    // Em empate fica a primeira em ordem alfabética.
    let best = |score: &dyn Fn(&str) -> usize| {
        names.iter().rev().copied().max_by_key(|n| score(n)).filter(|n| score(n) > 0)
    };
    let found = best(&|n| hanging(&names, n)).or_else(|| best(&|n| mentions_of(skills, n)));
    found.or_else(|| names.first().copied()).unwrap_or_default().to_owned()
}

/// Um nome legível: a entrada quando as outras penduram nela, senão a pasta ou o repositório.
pub fn guess_name(names: &[&str], entry: &str, fallback: &str) -> String {
    if hanging(names, entry) > 0 {
        return entry.to_owned();
    }
    let base = if fallback.is_empty() { entry } else { fallback };
    let lower = base.to_lowercase();
    let suffix = ["-skills", "_skills", "-skill", "_skill"].iter().find(|s| lower.ends_with(*s));
    base[..base.len() - suffix.map_or(0, |s| s.len())].to_owned()
}

fn read_of(list: Vec<sources::Candidate>, origin: Origin, fallback: &str) -> Result<Read> {
    if list.is_empty() {
        bail!("Nenhuma SKILL.md encontrada para formar um sistema.");
    }
    let pairs: Vec<(&str, &str)> = list.iter().map(|c| (c.name.as_str(), c.text.as_str())).collect();
    let entry = guess_entry(&pairs);
    let names: Vec<&str> = pairs.iter().map(|p| p.0).collect();
    let package = Package {
        name: guess_name(&names, &entry, fallback),
        description: list.iter().find(|c| c.name == entry).map(|c| c.description.clone()).unwrap_or_default(),
        tools: list.iter().any(|c| c.has_scripts),
        skills: list
            .iter()
            .map(|c| PackageSkill {
                name: c.name.clone(),
                text: c.text.clone(),
                files: c.loaded().into_iter().map(|(p, t)| (p, t.into_bytes())).collect(),
            })
            .collect(),
        entry,
        origin,
        ..Default::default()
    };
    Ok(Read {
        package,
        skipped: list.iter().map(|c| c.skipped.len()).collect(),
        scripts: list.iter().map(|c| c.has_scripts).collect(),
    })
}

fn source(kind: &str, label: &str) -> Source {
    Source { kind: kind.into(), label: label.into(), ..Default::default() }
}

/// Uma pasta: todas as skills abaixo dela (um clone, a pasta de um plugin).
pub fn from_folder(dir: &Path) -> Result<Read> {
    if !dir.is_dir() {
        bail!("Escolha uma pasta.");
    }
    let git = git_info(dir);
    let remote = git.as_ref().map(|g| g.remote.clone()).unwrap_or_default();
    let label = match remote.split_once("github.com/") {
        Some((_, path)) => path.to_owned(),
        None if !remote.is_empty() => remote.clone(),
        None => disk::file_name(dir),
    };
    let found = native::find_skills(dir, 6);
    let list: Result<Vec<_>> =
        found.iter().take(60).map(|d| sources::from_dir(d, source("folder", &label))).collect();
    let origin = Origin {
        kind: "folder".into(),
        label,
        url: remote.clone(),
        repo: remote,
        commit: git.as_ref().map(|g| g.commit.clone()).unwrap_or_default(),
        path: dir.to_string_lossy().into_owned(),
        license: String::new(),
    };
    read_of(list?, origin, &disk::file_name(git.as_ref().map_or(dir, |g| &g.root)))
}

/// Skills achadas entre as de uma IA: as pastas delas, juntas.
pub fn from_dirs(dirs: &[PathBuf], name: &str, origin: Origin) -> Result<Read> {
    let list: Result<Vec<_>> =
        dirs.iter().map(|d| sources::from_dir(d, source("native", &origin.label))).collect();
    read_of(list?, origin, name)
}

/// Um link, lido no commit que ele aponta agora: o que se instala é exatamente o que se leu.
pub async fn from_github(url: &str, net: &dyn github::Net) -> Result<Read> {
    let link = github::parse_url(url)
        .context("Link do GitHub não reconhecido. Use o endereço de um repositório ou pasta.")?;
    let repo = format!("repos/{}/{}", link.owner, link.repo);
    let info = net.json(&repo).await?;
    let git_ref = link.git_ref.clone().or_else(|| info["default_branch"].as_str().map(str::to_owned));
    let git_ref = git_ref.unwrap_or_else(|| "main".into()).replace('/', "%2F");
    let commit = net.json(&format!("{repo}/commits/{git_ref}")).await?;
    let commit = commit["sha"].as_str().unwrap_or_default().to_owned();
    if commit.len() != 40 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("Não foi possível saber o commit desse link.");
    }
    let home = format!("https://github.com/{}/{}", link.owner, link.repo);
    let slash = if link.path.is_empty() { "" } else { "/" };
    let pinned = format!("{home}/tree/{commit}{slash}{}", link.path);
    let mut found = github::scan(&pinned, net).await?;
    for c in &mut found.candidates {
        github::fetch_files(c, net).await?;
    }
    let origin = Origin {
        kind: "github".into(),
        label: format!("{}/{}", link.owner, link.repo),
        url: pinned,
        repo: home,
        commit,
        path: link.path.clone(),
        license: github::license(&info),
    };
    read_of(found.candidates, origin, &link.repo)
}
