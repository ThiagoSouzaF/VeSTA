//! Instalar e remover um agent: a pasta dele e a tarefa no Agendador.

use std::fs;

use anyhow::{Context, Result, bail};
use serde_json::Value;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
use vesta_contract::now;

use crate::{
    folder::Runner,
    package::{FORMAT, Package, package_hash},
    records::{Install, Installed, write_json},
    scheduler::{self, Task},
};

/// "Bom dia do VeSTA" vira "bom-dia-do-vesta": a pasta e o nome da tarefa.
fn slug_of(name: &str) -> String {
    let plain: String = name.nfd().filter(|c| !is_combining_mark(*c)).collect::<String>().to_lowercase();
    let words: Vec<&str> =
        plain.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let slug: String = words.join("-").chars().take(40).collect();
    match slug.trim_end_matches('-') {
        "" => "agent".into(),
        slug => slug.into(),
    }
}
fn check_package(p: &Package) -> Result<()> {
    if p.format != FORMAT {
        bail!("Pacote de agent em formato desconhecido");
    }
    if p.vesta_id.is_empty() || p.name.trim().is_empty() || p.prompt.trim().is_empty() {
        bail!("Pacote de agent incompleto");
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
    if let Some(bad) = p.skills.iter().find(|s| s.name.is_empty() || !s.name.chars().all(plain)) {
        bail!("Nome de skill inválido: {}", bad.name);
    }
    Ok(())
}

impl Runner {
    /// Um agent novo ganha uma pasta; o mesmo (pelo `vestaId`) de novo mantém a pasta, as execuções e o `work/`.
    pub async fn install(&self, mut package: Package) -> Result<Install> {
        check_package(&package)?;
        let prev = self.slugs().into_iter().filter_map(|s| self.agent(&s).ok().map(|a| (s, a)));
        let prev = prev.into_iter().find(|(_, a)| a.package.vesta_id == package.vesta_id);
        let updated = prev.is_some();
        let (slug, installed_at) = match prev {
            Some((slug, a)) => (slug, a.installed_at),
            None => {
                let base = slug_of(&package.name);
                let mut slug = base.clone();
                for n in 2.. {
                    if !self.dir(&slug)?.exists() {
                        break;
                    }
                    slug = format!("{base}-{n}");
                }
                (slug, now())
            }
        };
        let dir = self.dir(&slug)?;
        fs::create_dir_all(dir.join("work"))?;
        fs::create_dir_all(dir.join("runs"))?;
        let skills = dir.join("skills");
        if skills.exists() {
            fs::remove_dir_all(&skills)?;
        }
        fs::create_dir(&skills)?;
        if package.hash.is_empty() {
            package.hash = package_hash(&package);
        }
        let mut skill_names = Vec::new();
        for skill in std::mem::take(&mut package.skills) {
            fs::write(skills.join(format!("{}.md", skill.name)), skill.body)?;
            skill_names.push(skill.name);
        }
        let task = self.schedule(&slug, &package).await?;
        let agent = Installed { slug, skill_names, installed_at, updated_at: now(), task, package };
        // O `agent.json` do app antigo não tem `skills`: os nomes estão em `skillNames`.
        let mut json = serde_json::to_value(&agent)?;
        if let Some(fields) = json.as_object_mut() {
            fields.shift_remove("skills");
        }
        write_json(&dir.join("agent.json"), &json)?;
        Ok(Install { slug: agent.slug, hash: agent.package.hash, task: agent.task, updated })
    }

    /// Troca a tarefa do agent e devolve o nome dela; vazio quando nada fica agendado.
    async fn schedule(&self, slug: &str, package: &Package) -> Result<String> {
        let config = self.config();
        let launcher = config.get("launcher");
        let exe = launcher.and_then(|l| l.get("exe")).and_then(Value::as_str).filter(|e| !e.is_empty());
        let (Some(exe), "windows") = (exe, self.scheduler_kind()) else { return Ok(String::new()) };
        let mut args: Vec<String> = launcher
            .and_then(|l| l.get("args"))
            .and_then(|a| serde_json::from_value(a.clone()).ok())
            .unwrap_or_default();
        args.extend(["run", slug, "--home"].map(String::from));
        args.push(self.home.to_string_lossy().into_owned());
        let task = Task {
            name: &package.name,
            schedule: &package.schedule,
            catch_up: package.catch_up,
            command: exe,
            args: &args,
        };
        let name = self.task_name(slug);
        match scheduler::task_xml(&task, chrono::Local::now()) {
            Some(xml) => {
                scheduler::create(&self.schtasks, &name, &xml).await?;
                Ok(name)
            }
            None => {
                scheduler::delete(&self.schtasks, &name).await;
                Ok(String::new())
            }
        }
    }

    pub async fn remove(&self, slug: &str) -> Result<()> {
        self.agent(slug)?;
        if self.running(slug).is_some() {
            bail!("O agent está rodando; espere terminar");
        }
        if self.scheduler_kind() == "windows" {
            scheduler::delete(&self.schtasks, &self.task_name(slug)).await;
        }
        let dir = self.dir(slug)?;
        fs::remove_dir_all(&dir).with_context(|| format!("Não deu para apagar {}", dir.display()))
    }
}
