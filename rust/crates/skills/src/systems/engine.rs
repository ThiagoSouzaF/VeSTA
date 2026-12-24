//! Ler, instalar e cuidar dos sistemas. Um sistema com scripts só entra quando a pessoa confia naquele conteúdo, e o
//! VeSTA não roda nada dele (só os programas do que ele próprio traz).

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result, bail};
use vesta_contract::{event::Domain, new_id, now, systems::*};

use super::{detect, runtime, sources, sources::Read};
use crate::{Ctx, disk, format, locked};

const MAX_SCANS: usize = 4;

pub type Scans = VecDeque<(String, Read)>;

pub fn found(ctx: &Ctx) -> Vec<FoundSystem> {
    detect::detect(&ctx.native())
}

fn read_local(ctx: &Ctx, input: SystemInput) -> Result<Read> {
    match input {
        SystemInput::Folder(path) => sources::from_folder(Path::new(&path)),
        SystemInput::Found(key) => {
            let group = found(ctx).into_iter().find(|g| g.key == key);
            let group = group.context("Esse sistema não está mais nas suas IAs.")?;
            let dirs: Vec<PathBuf> = group.skills.iter().map(|s| PathBuf::from(&s.dir)).collect();
            let origin = Origin {
                kind: "native".into(),
                label: group.label,
                url: group.remote.clone(),
                repo: group.remote,
                commit: group.commit,
                ..Default::default()
            };
            let mut read = sources::from_dirs(&dirs, &group.name, origin)?;
            read.package.entry = group.entry;
            Ok(read)
        }
        SystemInput::Github(_) => bail!("O GitHub é lido à parte"),
    }
}

pub async fn scan(ctx: Arc<Ctx>, ScanSystem(input): ScanSystem) -> Result<SystemPreview> {
    let read = match input {
        SystemInput::Github(url) => sources::from_github(&url, ctx.net.as_ref()).await?,
        input => {
            let c = ctx.clone();
            tokio::task::spawn_blocking(move || read_local(&c, input)).await??
        }
    };
    let package = &read.package;
    let preview = SystemPreview {
        scan: new_id(),
        name: package.name.clone(),
        description: package.description.clone(),
        entry: package.entry.clone(),
        origin: package.origin.clone(),
        tools: package.tools,
        hash: package.hash(),
        exists: ctx.systems.get(&format::slug(&package.name)).is_some(),
        skills: package
            .skills
            .iter()
            .enumerate()
            .map(|(i, s)| PreviewSkill {
                name: s.name.clone(),
                description: format::clip(format::parse(&s.text).get("description"), 600),
                files: s.files.len(),
                skipped: read.skipped[i],
                scripts: read.scripts[i],
                tokens: format::tokens(&s.text),
            })
            .collect(),
    };
    let mut scans = locked(&ctx.system_scans);
    while scans.len() >= MAX_SCANS {
        scans.pop_front();
    }
    scans.push_back((preview.scan.clone(), read));
    Ok(preview)
}

pub fn install(ctx: &Ctx, request: InstallSystem) -> Result<SystemMeta> {
    let mut package = {
        let scans = locked(&ctx.system_scans);
        let read = scans.iter().find(|s| s.0 == request.scan);
        read.context("A leitura expirou. Leia o sistema de novo.")?.1.package.clone()
    };
    if package.tools {
        let hash = package.hash();
        if request.trust.as_deref() != Some(&hash) {
            bail!("Este sistema traz scripts. Confirme que confia nesta origem para instalar.");
        }
        let commit = package.origin.commit.clone();
        package.trusted = Some(Trust { commit, at: now(), by: None, hash: Some(hash) });
    }
    if !request.name.trim().is_empty() {
        package.name = request.name.trim().to_owned();
    }
    if !request.entry.is_empty() {
        package.entry = request.entry;
    }
    let _disk = ctx.lock_disk();
    let meta = ctx.systems.install(package, request.replace)?;
    locked(&ctx.system_scans).retain(|s| s.0 != request.scan);
    ctx.changed(Domain::Systems);
    Ok(meta)
}

pub fn update(ctx: &Ctx, r: UpdateSystem) -> Result<SystemMeta> {
    let _disk = ctx.lock_disk();
    let meta = ctx.systems.update(&r.id, r.enabled, r.entry)?;
    ctx.changed(Domain::Systems);
    Ok(meta)
}

pub fn read(ctx: &Ctx, ReadSystem(id): ReadSystem) -> Result<SystemDetail> {
    let meta = ctx.systems.must(&id)?;
    Ok(SystemDetail {
        entry_text: ctx.systems.read_skill(&id, &meta.entry)?,
        dir: ctx.systems.dir(&id).to_string_lossy().into_owned(),
        meta,
    })
}

pub fn delete(ctx: &Ctx, DeleteSystem(id): DeleteSystem) -> Result<()> {
    let _disk = ctx.lock_disk();
    let meta = ctx.systems.must(&id)?;
    disk::remove_dir(&ctx.systems.root.join(".bin").join(&meta.id))?;
    // O que vem com o VeSTA não volta depois de removido.
    if meta.origin.kind == "vesta" {
        runtime::forget(ctx, &meta.id)?;
    }
    ctx.systems.remove(&id)?;
    ctx.changed(Domain::Systems);
    Ok(())
}
