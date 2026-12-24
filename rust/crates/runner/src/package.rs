//! O pacote que o VeSTA monta para instalar um agent num lugar, igual ao do app antigo: o executor em Node de uma VPS
//! lê este mesmo JSON.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use vesta_contract::{
    Extra,
    agents::{Agent, LessonStatus, Schedule, SkillText},
    ai::{Mode, Provider},
};

pub const FORMAT: u32 = 1;

/// A ordem dos campos é a do app antigo: a impressão digital sai do JSON nesta ordem.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Package {
    pub format: u32,
    pub vesta_id: String,
    pub name: String,
    pub prompt: String,
    pub provider: Provider,
    pub model: String,
    pub mode: Mode,
    pub schedule: Schedule,
    pub catch_up: bool,
    pub lessons: Vec<String>,
    pub criteria: Vec<String>,
    pub check: bool,
    pub skills: Vec<SkillText>,
    pub cwd: Option<String>,
    pub project_name: String,
    #[serde(flatten)]
    pub extra: Extra,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hash: String,
}

impl Package {
    /// `cwd`: a pasta do projeto, só neste PC (numa VPS o agent trabalha na pasta dele).
    pub fn new(agent: &Agent, cwd: Option<String>, project_name: String, skills: Vec<SkillText>) -> Self {
        let mut package = Self {
            format: FORMAT,
            vesta_id: agent.id.clone(),
            name: agent.name.clone(),
            prompt: agent.prompt.clone(),
            provider: agent.provider,
            model: agent.model.clone(),
            // Não há quem aprove um passo: "Perguntar antes" roda como "Consultar".
            mode: if agent.mode == Mode::Edit { Mode::Edit } else { Mode::Read },
            schedule: agent.schedule.clone(),
            catch_up: agent.catch_up,
            lessons: agent.lessons_with(LessonStatus::Kept).map(|l| l.text.clone()).collect(),
            criteria: agent.criteria.clone(),
            check: agent.check,
            skills,
            cwd,
            project_name,
            extra: Extra::new(),
            hash: String::new(),
        };
        package.hash = package_hash(&package);
        package
    }
}

/// O que torna duas instalações iguais: o VeSTA compara para saber se uma ficou antiga.
pub fn package_hash(package: &Package) -> String {
    let json = serde_json::to_string(&Package { hash: String::new(), ..package.clone() })
        .expect("o pacote só tem texto, números e listas");
    let digest = Sha256::digest(json.as_bytes());
    digest.iter().take(6).map(|b| format!("{b:02x}")).collect()
}
