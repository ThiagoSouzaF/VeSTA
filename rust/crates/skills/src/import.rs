//! A importação: ler uma origem, criar rascunhos (como veio ou adaptados por uma IA) e salvar o que a pessoa aprovar.
//! Os rascunhos ficam só na memória.

use std::{collections::VecDeque, path::PathBuf, sync::Arc};

use anyhow::{Context as _, Result, bail};
use tokio::task::AbortHandle;
use vesta_contract::{
    ai::{AskAi, Provider},
    event::Domain,
    new_id,
    redact::redact,
    skills::*,
};

use crate::{Ctx, adapt, format, github, health, library::NewSkill, sources, sources::Candidate};

pub const MAX_PARALLEL: usize = 3;
const MAX_SCANS: usize = 5;

#[derive(Default)]
pub struct Imports {
    scans: VecDeque<(String, Vec<Candidate>)>,
    drafts: Vec<Entry>,
}

struct Entry {
    view: Draft,
    text: String,
    candidate: Candidate,
    task: Option<AbortHandle>,
}

impl Imports {
    fn entry(&mut self, id: &str) -> Result<&mut Entry> {
        self.drafts.iter_mut().find(|d| d.view.id == id).context("Rascunho não encontrado")
    }
}

fn known(ctx: &Ctx) -> Vec<(String, String)> {
    ctx.library.list().into_iter().map(|s| (s.name, s.description)).collect()
}

fn check(c: &Candidate, name: &str, text: &str, others: &[(String, String)]) -> Vec<Finding> {
    health::check(name, text, &c.loaded(), others)
}

/// O rascunho como a tela o vê agora (saúde e "já existe" são recalculados).
fn view(ctx: &Ctx, entry: &Entry, others: &[(String, String)]) -> Draft {
    let mut draft = entry.view.clone();
    draft.exists = ctx.library.get(&draft.name).is_some();
    if !entry.text.is_empty() {
        draft.tokens = format::tokens(&entry.text);
        draft.health = check(&entry.candidate, &draft.name, &entry.text, others);
    }
    draft
}

pub fn drafts(ctx: &Ctx) -> Vec<Draft> {
    let others = known(ctx);
    ctx.imports().drafts.iter().map(|d| view(ctx, d, &others)).collect()
}

fn read_source(ctx: &Ctx, input: ScanInput) -> Result<Vec<Candidate>> {
    Ok(match input {
        ScanInput::Paste(text) => vec![sources::from_text(&text, "paste")?],
        ScanInput::Path(path) => sources::from_path(&PathBuf::from(path))?,
        ScanInput::Native(dir) => {
            // Só uma pasta que a busca das IAs listou: a tela não aponta um caminho qualquer.
            let found =
                ctx.native().into_iter().find(|s| s.dir == dir).context("Skill não encontrada nesta IA.")?;
            let label = format!("{} · {}", found.provider.name(), found.label);
            let source = Source { kind: "native".into(), label, ..Default::default() };
            vec![sources::from_dir(&PathBuf::from(&found.dir), source)?]
        }
        ScanInput::Github(_) => bail!("O GitHub é lido à parte"),
    })
}

pub async fn scan(ctx: Arc<Ctx>, ScanSkills(input): ScanSkills) -> Result<Scan> {
    let (candidates, label, truncated) = match input {
        ScanInput::Github(url) => {
            let found = github::scan(&url, ctx.net.as_ref()).await?;
            (found.candidates, found.label, found.truncated)
        }
        input => {
            let c = ctx.clone();
            (tokio::task::spawn_blocking(move || read_source(&c, input)).await??, String::new(), false)
        }
    };
    let id = new_id();
    let others = known(&ctx);
    let label = match candidates.first() {
        Some(first) if label.is_empty() => first.source.label.clone(),
        _ => label,
    };
    let shown = candidates
        .iter()
        .enumerate()
        .map(|(key, c)| ScanCandidate {
            key,
            name: c.name.clone(),
            description: c.description.clone(),
            files: c.files.len(),
            skipped: c.skipped.clone(),
            has_scripts: c.has_scripts,
            license: c.source.license.clone(),
            exists: ctx.library.get(&c.name).is_some(),
            tokens: format::tokens(&c.text),
            health: check(c, &c.name, &c.text, &others),
        })
        .collect();
    let mut imports = ctx.imports();
    // Só as últimas leituras ficam (cada uma pode guardar os SKILL.md de um repositório inteiro).
    while imports.scans.len() >= MAX_SCANS {
        imports.scans.pop_front();
    }
    imports.scans.push_back((id.clone(), candidates));
    Ok(Scan { id, label, truncated, candidates: shown })
}

/// Os candidatos escolhidos; os arquivos de apoio do GitHub só são baixados agora.
async fn picked(ctx: &Ctx, scan: &str, keys: &[usize]) -> Result<Vec<Candidate>> {
    let mut list: Vec<Candidate> = {
        let imports = ctx.imports();
        let found =
            imports.scans.iter().find(|s| s.0 == scan).context("A leitura expirou. Comece de novo.")?;
        keys.iter().filter_map(|k| found.1.get(*k).cloned()).collect()
    };
    if list.is_empty() {
        bail!("Escolha ao menos uma skill.");
    }
    for c in &mut list {
        github::fetch_files(c, ctx.net.as_ref()).await?;
    }
    Ok(list)
}

fn entry(candidate: Candidate, status: DraftStatus, provider: Option<Provider>) -> Entry {
    let view = Draft {
        id: new_id(),
        name: candidate.name.clone(),
        status,
        provider,
        original_tokens: format::tokens(&candidate.text),
        source: candidate.source.clone(),
        has_scripts: candidate.has_scripts,
        ..Default::default()
    };
    let text = if status == DraftStatus::Ready { candidate.text.clone() } else { String::new() };
    Entry { view, text, candidate, task: None }
}

pub async fn keep(ctx: Arc<Ctx>, KeepSkills { scan, keys }: KeepSkills) -> Result<Vec<String>> {
    let list = picked(&ctx, &scan, &keys).await?;
    let entries: Vec<Entry> = list.into_iter().map(|c| entry(c, DraftStatus::Ready, None)).collect();
    let ids = entries.iter().map(|e| e.view.id.clone()).collect();
    ctx.imports().drafts.extend(entries);
    ctx.changed(Domain::Skills);
    Ok(ids)
}

pub async fn adapt_all(ctx: Arc<Ctx>, request: AdaptSkills) -> Result<Vec<String>> {
    let list = picked(&ctx, &request.scan, &request.keys).await?;
    let mut ids = Vec::new();
    for c in list {
        let e = entry(c, DraftStatus::Waiting, Some(request.provider));
        let id = e.view.id.clone();
        ctx.imports().drafts.push(e);
        start(&ctx, &id, request.model.clone(), request.lang.clone())?;
        ids.push(id);
    }
    ctx.changed(Domain::Skills);
    Ok(ids)
}

pub fn redo(ctx: &Arc<Ctx>, RedoDraft { id, provider, model }: RedoDraft) -> Result<()> {
    {
        let mut imports = ctx.imports();
        let e = imports.entry(&id)?;
        if e.view.status == DraftStatus::Running {
            bail!("Essa skill ainda está sendo adaptada");
        }
        let view = &mut e.view;
        (view.status, view.provider) = (DraftStatus::Waiting, Some(provider));
        view.error.clear();
        view.changes.clear();
        view.compat.clear();
        e.text.clear();
    }
    start(ctx, &id, model, String::new())?;
    ctx.changed(Domain::Skills);
    Ok(())
}

/// Põe o rascunho na fila da IA: no máximo três adaptações ao mesmo tempo.
fn start(ctx: &Arc<Ctx>, id: &str, model: String, lang: String) -> Result<()> {
    let (c, draft) = (ctx.clone(), id.to_owned());
    let task = ctx.hub.spawn(async move { run(c, draft, model, lang).await });
    ctx.imports().entry(id)?.task = Some(task.abort_handle());
    Ok(())
}

async fn run(ctx: Arc<Ctx>, id: String, model: String, lang: String) {
    let Ok(_slot) = ctx.slots.clone().acquire_owned().await else { return };
    let others = known(&ctx);
    let ask = {
        let mut imports = ctx.imports();
        let Ok(e) = imports.entry(&id) else { return };
        e.view.status = DraftStatus::Running;
        let found = check(&e.candidate, &e.view.name, &e.candidate.text, &others);
        let prompt = adapt::prompt(&e.candidate, &lang, &found);
        e.view.provider.map(|provider| (AskAi::reading(provider, model, prompt), e.view.name.clone()))
    };
    let Some((request, name)) = ask else { return };
    ctx.changed(Domain::Skills);
    let reply = ctx.hub.ask(request).await.and_then(|r| adapt::parse_reply(&r, &name));
    if let Ok(e) = ctx.imports().entry(&id) {
        match reply {
            Ok(done) => {
                e.view.status = DraftStatus::Ready;
                (e.view.changes, e.view.compat, e.text) = (done.changes, done.compat, done.text);
            }
            Err(error) => {
                e.view.status = DraftStatus::Error;
                e.view.error = format::clip(&redact(&error.to_string()), 600);
            }
        }
    }
    ctx.changed(Domain::Skills);
}

pub fn read(ctx: &Ctx, ReadDraft(id): ReadDraft) -> Result<DraftDetail> {
    let others = known(ctx);
    let mut imports = ctx.imports();
    let e = imports.entry(&id)?;
    Ok(DraftDetail {
        draft: view(ctx, e, &others),
        text: e.text.clone(),
        original: e.candidate.text.clone(),
        files: e.candidate.files.iter().map(|f| f.path.clone()).collect(),
    })
}

pub fn update(ctx: &Ctx, patch: UpdateDraft) -> Result<Draft> {
    let others = known(ctx);
    let draft = {
        let mut imports = ctx.imports();
        let e = imports.entry(&patch.id)?;
        if let Some(text) = patch.text {
            if text.trim().is_empty() {
                bail!("A skill não pode ficar vazia");
            }
            e.text = text;
        }
        if let Some(name) = patch.name {
            let name = format::slug(&name);
            if name.is_empty() {
                bail!("Nome inválido: use letras minúsculas, números e \"-\"");
            }
            if !e.text.is_empty() {
                e.text = format::with_field(&e.text, "name", &name);
            }
            e.view.name = name;
        }
        e.view.mode = patch.mode.unwrap_or(e.view.mode);
        view(ctx, e, &others)
    };
    ctx.changed(Domain::Skills);
    Ok(draft)
}

pub fn save(ctx: &Ctx, SaveDrafts { ids, replace }: SaveDrafts) -> Result<Vec<String>> {
    let _disk = ctx.lock_disk();
    let mut saved = Vec::new();
    for id in ids {
        let skill = {
            let mut imports = ctx.imports();
            let e = imports.entry(&id)?;
            if e.view.status != DraftStatus::Ready {
                continue;
            }
            let c = &e.candidate;
            NewSkill {
                name: e.view.name.clone(),
                text: e.text.clone(),
                description: c.description.clone(),
                files: c.loaded(),
                original: Some((c.text.clone(), c.loaded())),
                source: c.source.clone(),
                compat: e.view.compat.clone(),
                adapted_by: e.view.provider.filter(|_| !e.view.compat.is_empty()).map(|p| p.id().into()),
                changes: e.view.changes.clone(),
                mode: e.view.mode,
            }
        };
        let name = skill.name.clone();
        ctx.library.install(skill, replace)?;
        ctx.imports().drafts.retain(|d| d.view.id != id);
        saved.push(name);
    }
    ctx.changed(Domain::Skills);
    Ok(saved)
}

pub fn discard(ctx: &Ctx, DiscardDrafts(ids): DiscardDrafts) -> Result<()> {
    ctx.imports().drafts.retain(|d| {
        let drop = ids.contains(&d.view.id);
        if let (true, Some(task)) = (drop, &d.task) {
            task.abort();
        }
        !drop
    });
    ctx.changed(Domain::Skills);
    Ok(())
}
