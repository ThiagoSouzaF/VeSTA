//! A biblioteca do VeSTA, uma pasta por skill em `<dados>/skills`:
//! `SKILL.md`, `files/**`, `original/**` (o que foi importado), `skill.json` e `versions/<n>.md`.

use std::{collections::BTreeMap, fs, path::PathBuf};

use anyhow::{Context, Result, bail};
use vesta_contract::{
    now,
    refine::{MAX_VERSIONS, clean_note},
    skills::{Recent, SkillDetail, SkillMeta, SkillMode, Source, SupportFile},
};

use crate::{disk, format};

const PROVIDERS: [&str; 4] = ["claude", "codex", "opencode", "drael"];
const MAX_RECENT: usize = 10;

pub struct Library {
    pub root: PathBuf,
}

/// Uma skill pronta para entrar na biblioteca.
#[derive(Default)]
pub struct NewSkill {
    pub name: String,
    pub text: String,
    pub description: String,
    pub files: Vec<(String, String)>,
    pub original: Option<(String, Vec<(String, String)>)>,
    pub source: Source,
    pub compat: BTreeMap<String, String>,
    pub adapted_by: Option<String>,
    pub changes: Vec<String>,
    pub mode: SkillMode,
}

fn bytes(files: &[(String, String)]) -> impl Iterator<Item = (&str, &[u8])> {
    files.iter().map(|(p, t)| (p.as_str(), t.as_bytes()))
}

fn normalized(compat: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    PROVIDERS
        .iter()
        .map(|p| {
            let value = compat.get(*p).map(|v| v.trim()).filter(|v| !v.is_empty()).unwrap_or("ok");
            ((*p).to_owned(), format::clip(value, 200))
        })
        .collect()
}

impl Library {
    pub(crate) fn dir(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn load(&self, name: &str) -> Option<SkillMeta> {
        if !format::is_name(name) || !self.dir(name).join("SKILL.md").is_file() {
            return None;
        }
        let meta: SkillMeta = disk::read_json(&self.dir(name).join("skill.json"))
            .inspect_err(|e| eprintln!("Ficha ilegível: {e:#}"))
            .ok()?;
        (meta.name == name).then_some(meta)
    }

    pub fn list(&self) -> Vec<SkillMeta> {
        disk::subdirs(&self.root).iter().filter_map(|d| self.load(&disk::file_name(d))).collect()
    }

    pub fn get(&self, name: &str) -> Option<SkillMeta> {
        self.load(name)
    }

    pub(crate) fn must(&self, name: &str) -> Result<SkillMeta> {
        self.load(name).with_context(|| format!("Skill não encontrada: {name}"))
    }

    pub(crate) fn save_meta(&self, meta: &SkillMeta) -> Result<()> {
        disk::write_json(&self.dir(&meta.name).join("skill.json"), meta)
    }

    pub fn read(&self, name: &str) -> Result<SkillDetail> {
        let meta = self.must(name)?;
        let dir = self.dir(name);
        let files = disk::walk(&dir.join("files"))
            .into_iter()
            .map(|path| SupportFile {
                size: fs::metadata(dir.join("files").join(&path)).map_or(0, |m| m.len()),
                script: format::is_script(&path),
                path,
            })
            .collect();
        Ok(SkillDetail {
            meta,
            text: disk::read_text(&dir.join("SKILL.md"))?,
            original: disk::read_text(&dir.join("original/SKILL.md")).ok(),
            files,
        })
    }

    pub fn read_file(&self, name: &str, rel: &str) -> Result<String> {
        self.must(name)?;
        let file = disk::safe_rel(rel).map(|r| self.dir(name).join("files").join(r)).filter(|f| f.is_file());
        let Some(file) = file else { bail!("Arquivo não encontrado nesta skill: {rel}") };
        Ok(format::clip(&disk::read_text(&file)?, format::MAX_FILE_BYTES as usize))
    }

    /// Guarda o SKILL.md que vai ser trocado como a versão mais nova em `<dir>/versions`.
    fn keep_version(
        dir: &std::path::Path,
        versions: &mut Vec<serde_json::Value>,
        text: &str,
        note: &str,
    ) -> Result<()> {
        let n = versions.iter().filter_map(|v| v["n"].as_u64()).max().unwrap_or(0) + 1;
        disk::write(&dir.join(format!("versions/{n}.md")), text.as_bytes())?;
        let entry = serde_json::json!({ "note": clean_note(note), "tokens": format::tokens(text), "n": n, "at": now() });
        versions.insert(0, entry);
        for old in versions.split_off(versions.len().min(MAX_VERSIONS)) {
            if let Some(n) = old["n"].as_u64() {
                let _ = fs::remove_file(dir.join(format!("versions/{n}.md")));
            }
        }
        Ok(())
    }

    /// Instala. Com `replace`, uma skill de mesmo nome é atualizada e mantém ligada, modo, uso e versões.
    pub fn install(&self, skill: NewSkill, replace: bool) -> Result<SkillMeta> {
        let name = skill.name.clone();
        if !format::is_name(&name) {
            bail!("Nome de skill inválido: use letras minúsculas, números e \"-\"");
        }
        let old = self.get(&name);
        if old.is_some() && !replace {
            bail!("Já existe uma skill /{name}. Renomeie ou atualize a existente.");
        }
        let dir = self.dir(&name);
        let parsed = format::parse(&skill.text);
        let description = match parsed.get("description") {
            "" => &skill.description,
            declared => declared,
        };
        let or = |value: String, fallback: &str| if value.is_empty() { fallback.to_owned() } else { value };
        let mut source = skill.source;
        source.kind = or(source.kind, "paste");
        source.label = format::clip(&or(source.label, "Criadas por você"), 120);
        let time = now();
        let previous = old.clone().unwrap_or_default();
        let mut meta = SkillMeta {
            name: name.clone(),
            description: format::clip(description, 1024),
            source,
            enabled: old.as_ref().is_none_or(|o| o.enabled),
            mode: old.as_ref().map_or(skill.mode, |o| o.mode),
            compat: normalized(&skill.compat),
            adapted_by: skill.adapted_by,
            changes: skill.changes.iter().take(12).map(|c| format::clip(c, 300)).collect(),
            tokens: format::tokens(&skill.text),
            created_at: if previous.created_at > 0 { previous.created_at } else { time },
            updated_at: time,
            proposal: None,
            ..previous
        };
        disk::replace_dir(&dir, |tmp| {
            disk::write(&tmp.join("SKILL.md"), skill.text.as_bytes())?;
            disk::write_files(&tmp.join("files"), bytes(&skill.files))?;
            if let Some((text, files)) = &skill.original {
                disk::write(&tmp.join("original/SKILL.md"), text.as_bytes())?;
                disk::write_files(&tmp.join("original"), bytes(files))?;
            }
            if old.is_some() {
                for file in disk::walk(&dir.join("versions")) {
                    disk::write(
                        &tmp.join("versions").join(&file),
                        &fs::read(dir.join("versions").join(&file))?,
                    )?;
                }
                let before = disk::read_text(&dir.join("SKILL.md"))?;
                if before != skill.text {
                    Self::keep_version(tmp, &mut meta.versions, &before, "Antes de atualizar")?;
                }
            }
            disk::write_json(&tmp.join("skill.json"), &meta)
        })?;
        Ok(meta)
    }

    pub fn update(
        &self,
        name: &str,
        enabled: Option<bool>,
        mode: Option<SkillMode>,
        text: Option<&str>,
    ) -> Result<SkillMeta> {
        let mut meta = self.must(name)?;
        meta.enabled = enabled.unwrap_or(meta.enabled);
        meta.mode = mode.unwrap_or(meta.mode);
        if let Some(text) = text {
            self.write_text(&mut meta, text, "Editada à mão")?;
        }
        meta.updated_at = now();
        self.save_meta(&meta)?;
        Ok(meta)
    }

    /// Troca o SKILL.md, guardando o anterior como versão com o motivo.
    pub fn rewrite(&self, name: &str, text: &str, note: &str) -> Result<()> {
        let mut meta = self.must(name)?;
        self.write_text(&mut meta, text, note)?;
        meta.updated_at = now();
        self.save_meta(&meta)
    }

    fn write_text(&self, meta: &mut SkillMeta, text: &str, note: &str) -> Result<()> {
        if text.trim().is_empty() {
            bail!("A skill não pode ficar vazia");
        }
        let dir = self.dir(&meta.name);
        let before = disk::read_text(&dir.join("SKILL.md"))?;
        if before != text {
            Self::keep_version(&dir, &mut meta.versions, &before, note)?;
        }
        disk::write(&dir.join("SKILL.md"), text.as_bytes())?;
        let parsed = format::parse(text);
        if !parsed.get("description").is_empty() {
            meta.description = format::clip(parsed.get("description"), 1024);
        }
        meta.tokens = format::tokens(text);
        Ok(())
    }

    /// Um uso, e o chat em que aconteceu (a evidência que um refino lê).
    pub fn used(&self, name: &str, chat: &str) -> Result<()> {
        let mut meta = self.must(name)?;
        let at = now();
        if !chat.is_empty() {
            meta.recent.retain(|r| r.chat_id != chat);
            meta.recent.insert(0, Recent { chat_id: chat.to_owned(), at });
            meta.recent.truncate(MAX_RECENT);
        }
        meta.uses += 1;
        meta.last_used_at = at;
        self.save_meta(&meta)
    }

    pub fn remove(&self, name: &str) -> Result<()> {
        self.must(name)?;
        disk::remove_dir(&self.dir(name))
    }
}
