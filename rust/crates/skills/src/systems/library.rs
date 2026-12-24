//! Uma pasta por sistema em `<dados>/systems/<id>`: `system.json`, `skills/<nome>/**`, `repo/**` (os programas, só dos
//! sistemas que o VeSTA traz) e `home/**` (os ajustes desses programas).

use std::{collections::HashSet, fs, path::PathBuf};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use vesta_contract::{now, systems::*};

use crate::{disk, format};

const MAX_SKILLS: usize = 40;
const MAX_FILES: usize = 600;
const MAX_BYTES: usize = 8_000_000;

pub type Files = Vec<(String, Vec<u8>)>;

#[derive(Clone, Default)]
pub struct PackageSkill {
    pub name: String,
    pub text: String,
    pub files: Files,
}

/// Um sistema pronto para instalar.
#[derive(Clone, Default)]
pub struct Package {
    pub id: String,
    pub name: String,
    pub description: String,
    pub origin: Origin,
    pub entry: String,
    pub skills: Vec<PackageSkill>,
    pub tools: bool,
    pub adapter: Option<String>,
    pub trusted: Option<Trust>,
    pub repo: Files,
}

impl Package {
    /// O que a pessoa confia: o conteúdo inteiro, caminho por caminho.
    pub fn hash(&self) -> String {
        let mut all: Vec<(String, &[u8])> =
            self.repo.iter().map(|(p, d)| (format!("repo/{p}"), &d[..])).collect();
        for skill in &self.skills {
            all.push((format!("skills/{}/SKILL.md", skill.name), skill.text.as_bytes()));
            all.extend(skill.files.iter().map(|(p, d)| (format!("skills/{}/{p}", skill.name), &d[..])));
        }
        all.sort_by(|a, b| a.0.cmp(&b.0));
        let mut hash = Sha256::new();
        for (path, data) in all {
            hash.update(format!("{path}\0{}\0", data.len()));
            hash.update(data);
        }
        hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }

    fn check_size(&self) -> Result<()> {
        let files = self.skills.iter().map(|s| 1 + s.files.len()).sum::<usize>() + self.repo.len();
        let bytes = self
            .skills
            .iter()
            .map(|s| s.text.len() + s.files.iter().map(|f| f.1.len()).sum::<usize>())
            .chain(self.repo.iter().map(|f| f.1.len()))
            .sum::<usize>();
        if files > MAX_FILES || bytes > MAX_BYTES {
            bail!("O sistema é grande demais para o VeSTA guardar");
        }
        Ok(())
    }
}

fn slices(files: &Files) -> impl Iterator<Item = (&str, &[u8])> {
    files.iter().map(|(p, d)| (p.as_str(), d.as_slice()))
}

pub struct SystemLibrary {
    pub root: PathBuf,
}

impl SystemLibrary {
    pub fn dir(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    pub fn get(&self, id: &str) -> Option<SystemMeta> {
        let file = self.dir(id).join("system.json");
        if !format::is_name(id) || !file.is_file() {
            return None;
        }
        let meta: SystemMeta =
            disk::read_json(&file).inspect_err(|e| eprintln!("Ficha ilegível: {e:#}")).ok()?;
        (meta.id == id).then_some(meta)
    }

    pub fn list(&self) -> Vec<SystemMeta> {
        let mut list: Vec<SystemMeta> =
            disk::subdirs(&self.root).iter().filter_map(|d| self.get(&disk::file_name(d))).collect();
        list.sort_by_key(|s| s.name.to_lowercase());
        list
    }

    pub fn must(&self, id: &str) -> Result<SystemMeta> {
        self.get(id).with_context(|| format!("Sistema não encontrado: {id}"))
    }

    pub fn read_skill(&self, id: &str, name: &str) -> Result<String> {
        let system = self.must(id)?;
        if !system.skills.iter().any(|s| s.name == name) {
            bail!("O sistema {} não tem a skill {name}", system.name);
        }
        disk::read_text(&self.dir(id).join("skills").join(name).join("SKILL.md"))
    }

    fn save(&self, meta: &SystemMeta) -> Result<()> {
        disk::write_json(&self.dir(&meta.id).join("system.json"), meta)
    }

    /// Com `replace`, mantém ligado ou desligado, o uso e os ajustes dos programas.
    pub fn install(&self, package: Package, replace: bool) -> Result<SystemMeta> {
        let id = format::slug(if package.id.is_empty() { &package.name } else { &package.id });
        if id.is_empty() {
            bail!("Dê um nome ao sistema (letras e números)");
        }
        let skills: Vec<&PackageSkill> = package.skills.iter().filter(|s| format::is_name(&s.name)).collect();
        if skills.is_empty() {
            bail!("Um sistema precisa de ao menos uma skill");
        }
        if skills.len() > MAX_SKILLS {
            bail!("Skills demais para um sistema (máximo {MAX_SKILLS})");
        }
        if skills.iter().map(|s| &s.name).collect::<HashSet<_>>().len() != skills.len() {
            bail!("Duas skills com o mesmo nome no sistema");
        }
        package.check_size()?;
        let entry = *skills.iter().find(|s| s.name == package.entry).unwrap_or(&skills[0]);
        let old = self.get(&id);
        if let Some(old) = &old
            && !replace
        {
            bail!("Já existe um sistema \"{}\". Remova ou atualize o existente.", old.name);
        }
        let time = now();
        let previous = old.clone().unwrap_or_default();
        let description = match package.description.as_str() {
            "" => format::parse(&entry.text).get("description").to_owned(),
            given => given.to_owned(),
        };
        let name = if package.name.is_empty() { &id } else { &package.name };
        let meta = SystemMeta {
            name: format::clip(name, 80),
            id: id.clone(),
            description: format::clip(&description, 600),
            origin: package.origin.clone(),
            entry: entry.name.clone(),
            skills: skills
                .iter()
                .map(|s| SystemSkill {
                    name: s.name.clone(),
                    description: format::clip(format::parse(&s.text).get("description"), 300),
                    tokens: format::tokens(&s.text),
                    files: s.files.len(),
                })
                .collect(),
            tools: package.tools,
            adapter: package.adapter.clone(),
            trusted: package.trusted.clone(),
            enabled: old.as_ref().is_none_or(|o| o.enabled),
            created_at: if previous.created_at > 0 { previous.created_at } else { time },
            updated_at: time,
            ..previous
        };
        let dir = self.dir(&id);
        disk::replace_dir(&dir, |tmp| {
            for skill in &skills {
                let folder = tmp.join("skills").join(&skill.name);
                disk::write(&folder.join("SKILL.md"), skill.text.as_bytes())?;
                disk::write_files(&folder, slices(&skill.files))?;
            }
            disk::write_files(&tmp.join("repo"), slices(&package.repo))?;
            for file in disk::walk(&dir.join("home")) {
                disk::write(&tmp.join("home").join(&file), &fs::read(dir.join("home").join(&file))?)?;
            }
            disk::write_json(&tmp.join("system.json"), &meta)
        })?;
        Ok(meta)
    }

    pub fn update(&self, id: &str, enabled: Option<bool>, entry: Option<String>) -> Result<SystemMeta> {
        let mut meta = self.must(id)?;
        meta.enabled = enabled.unwrap_or(meta.enabled);
        if let Some(entry) = entry {
            if !meta.skills.iter().any(|s| s.name == entry) {
                bail!("Essa skill não é do sistema");
            }
            meta.entry = entry;
        }
        meta.updated_at = now();
        self.save(&meta)?;
        Ok(meta)
    }

    pub fn used(&self, id: &str) -> Result<()> {
        let mut meta = self.must(id)?;
        meta.uses += 1;
        meta.last_used_at = now();
        self.save(&meta)
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        self.must(id)?;
        disk::remove_dir(&self.dir(id))
    }
}
