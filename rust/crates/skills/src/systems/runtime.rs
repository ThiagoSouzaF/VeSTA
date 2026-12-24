//! Os sistemas que o VeSTA traz (`<embutidos>/systems/<id>`: `system.json` e `repo/`, presos a um commit) e o que os
//! programas deles precisam num chat. Nada toca as pastas da pessoa: cada programa guarda os ajustes em
//! `<sistema>/home`. Os programas rodam com o `node` do computador.

use std::{collections::BTreeMap, fs, path::Path};

use anyhow::Result;
use serde::Deserialize;
use vesta_contract::{
    ai::{Connection, Connections, Provider},
    chat::ChatHead,
    now,
    systems::{Origin, SystemMeta, Trust},
};

use super::library::{Package, PackageSkill};
use crate::{Ctx, disk};

const RECORD: &str = "bundledSystems";
/// O único adaptador: o programa do 100x.
const ADAPTER: &str = "100x";
const PROGRAM: &str = "repo/bin/100x.mjs";

#[derive(Deserialize)]
struct Manifest {
    id: String,
    version: i64,
    name: String,
    #[serde(default)]
    description: String,
    entry: String,
    adapter: Option<String>,
    #[serde(default)]
    tools: bool,
    #[serde(default)]
    origin: Origin,
}

/// Semeia os embutidos, reescreve os comandos (o executável muda numa atualização) e limpa cópias de juiz esquecidas.
pub fn start(ctx: &Ctx) {
    if let Err(e) = seed(ctx) {
        eprintln!("Sistema embutido não instalado: {e:#}");
    }
    if let Err(e) = std::env::current_exe().map_err(Into::into).and_then(|exe| write_shims(ctx, &exe)) {
        eprintln!("Comandos dos sistemas não escritos: {e:#}");
    }
    let temp = ctx.temp.clone();
    ctx.hub.spawn(tokio::task::spawn_blocking(move || vesta_copy::remove_stale(&temp)));
}

fn packaged(dir: &Path, manifest: Manifest) -> Result<Package> {
    let repo: Vec<(String, Vec<u8>)> = disk::walk(&dir.join("repo"))
        .into_iter()
        .map(|p| Ok((p.clone(), fs::read(dir.join("repo").join(&p))?)))
        .collect::<Result<_>>()?;
    let mut skills = Vec::new();
    for (path, data) in &repo {
        let Some(name) = path.strip_prefix("skills/").and_then(|p| p.strip_suffix("/SKILL.md")) else {
            continue;
        };
        if name.contains('/') {
            continue;
        }
        let prefix = format!("skills/{name}/");
        let files = repo
            .iter()
            .filter(|f| f.0.starts_with(&prefix) && f.0 != *path)
            .map(|f| (f.0[prefix.len()..].to_owned(), f.1.clone()))
            .collect();
        let text = String::from_utf8_lossy(data).into_owned();
        skills.push(PackageSkill { name: name.to_owned(), text, files });
    }
    let commit = manifest.origin.commit.clone();
    let mut package = Package {
        id: manifest.id,
        name: manifest.name,
        description: manifest.description,
        entry: manifest.entry,
        adapter: manifest.adapter,
        tools: manifest.tools,
        origin: manifest.origin,
        skills,
        repo,
        trusted: None,
    };
    package.trusted = Some(Trust { commit, at: now(), by: Some("vesta".into()), hash: Some(package.hash()) });
    Ok(package)
}

/// Instala ou atualiza uma vez por versão. -1 no registro: a pessoa removeu, não volta.
fn seed(ctx: &Ctx) -> Result<()> {
    let mut done: BTreeMap<String, i64> = ctx.store.record(RECORD)?.unwrap_or_default();
    for dir in disk::subdirs(&ctx.bundled.join("systems")) {
        let manifest: Manifest = serde_json::from_str(&disk::read_text(&dir.join("system.json"))?)?;
        let (id, version) = (manifest.id.clone(), manifest.version);
        let current = done.get(&id).copied();
        if current == Some(-1) || (current >= Some(version) && ctx.systems.get(&id).is_some()) {
            continue;
        }
        ctx.systems.install(packaged(&dir, manifest)?, true)?;
        done.insert(id, version);
    }
    ctx.store.save_record(RECORD, &done)
}

pub fn forget(ctx: &Ctx, id: &str) -> Result<()> {
    let mut done: BTreeMap<String, i64> = ctx.store.record(RECORD)?.unwrap_or_default();
    done.insert(id.to_owned(), -1);
    ctx.store.save_record(RECORD, &done)
}

/// Só roda programas do que o VeSTA traz, e só se o conteúdo no disco ainda for o embutido.
pub fn runs(ctx: &Ctx, meta: &SystemMeta) -> bool {
    if meta.adapter.as_deref() != Some(ADAPTER) || meta.origin.kind != "vesta" {
        return false;
    }
    let shipped = ctx.bundled.join("systems").join(&meta.id).join("repo");
    let installed = ctx.systems.dir(&meta.id).join("repo");
    let files = disk::walk(&shipped);
    !files.is_empty()
        && files.iter().all(
            |f| matches!((fs::read(shipped.join(f)), fs::read(installed.join(f))), (Ok(a), Ok(b)) if a == b),
        )
}

fn slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Um comando para o `sh` e outro para o `cmd`.
fn shim(dir: &Path, name: &str, program: &str, argument: &str) -> Result<()> {
    let unix = program.replace('\\', "/");
    let sh = format!(
        "#!/bin/sh\n# Gerado pelo VeSTA.\nexec \"{unix}\" \"{}\" \"$@\"\n",
        argument.replace('\\', "/")
    );
    let cmd = format!("@echo off\r\nrem Gerado pelo VeSTA.\r\n\"{program}\" \"{argument}\" %*\r\n");
    disk::write(&dir.join(name), sh.as_bytes())?;
    disk::write(&dir.join(format!("{name}.cmd")), cmd.as_bytes())
}

/// O juiz é o do VeSTA e nada roda sozinho por agenda.
fn settings(dir: &Path) -> Result<()> {
    let file = dir.join("home/config.json");
    let mut config: serde_json::Value =
        fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    if !config.is_object() {
        config = serde_json::json!({});
    }
    if config.get("version").is_none() {
        config["version"] = 1.into();
    }
    for (section, key, value) in [("review", "command", "vesta-judge"), ("watchdog", "mode", "off")] {
        if !config[section].is_object() {
            config[section] = serde_json::json!({});
        }
        config[section][key] = value.into();
    }
    disk::write_json(&file, &config)
}

fn write_shims(ctx: &Ctx, exe: &Path) -> Result<()> {
    for meta in ctx.systems.list().into_iter().filter(|m| runs(ctx, m)) {
        let bin = ctx.systems.root.join(".bin").join(&meta.id);
        let dir = ctx.systems.dir(&meta.id);
        shim(&bin, "100x", "node", &dir.join(PROGRAM).to_string_lossy())?;
        shim(&bin, "vesta-judge", &exe.to_string_lossy(), "--vesta-judge")?;
        settings(&dir)?;
    }
    Ok(())
}

/// O juiz de um chat: outra empresa quando há, senão um modelo mais leve da mesma.
pub fn judge_for(chat: &ChatHead, connections: &[Connection]) -> Option<(Provider, String)> {
    let installed = |p: Provider| connections.iter().any(|c| c.provider == p && c.exe.is_some());
    let other =
        [Provider::Claude, Provider::Codex].into_iter().find(|p| *p != chat.provider && installed(*p));
    let pick = other.or_else(|| {
        (chat.provider != Provider::Drael && installed(chat.provider)).then_some(chat.provider)
    })?;
    if pick != chat.provider {
        return Some((pick, String::new()));
    }
    let model = chat.model.to_lowercase();
    let heavy = model.is_empty() || model.contains("opus") || model.contains("fable");
    let model =
        if pick == Provider::Claude && heavy { "claude-sonnet-5-5".into() } else { chat.model.clone() };
    Some((pick, model))
}

/// As variáveis de um chat com um sistema que o VeSTA roda: os comandos primeiro no PATH, os ajustes e o juiz.
pub async fn chat_env(ctx: &Ctx, meta: &SystemMeta, chat: &ChatHead) -> Vec<(String, String)> {
    if !runs(ctx, meta) {
        return Vec::new();
    }
    let dir = ctx.systems.dir(&meta.id);
    let text = |p: std::path::PathBuf| p.to_string_lossy().into_owned();
    let bin = text(ctx.systems.root.join(".bin").join(&meta.id));
    let path = std::env::var("PATH").unwrap_or_default();
    let mut env = vec![
        ("PATH".to_owned(), format!("{bin};{path}")),
        ("X100_HOME".to_owned(), slash(&dir.join("home"))),
        ("X100_SKILLS_DIR".to_owned(), text(dir.join("skills"))),
    ];
    let connections = ctx.hub.ask(Connections::default()).await.unwrap_or_default();
    if let Some((provider, model)) = judge_for(chat, &connections) {
        let judge = serde_json::json!({ "provider": provider, "model": model });
        env.push(("VESTA_JUDGE".to_owned(), judge.to_string()));
    }
    env
}
