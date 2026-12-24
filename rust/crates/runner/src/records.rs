//! O que fica gravado na pasta de agents, nos mesmos nomes de campo do app antigo.

use std::{fs, path::Path};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use vesta_contract::{
    agents::{CheckResult, RunStatus, Schedule, Verdict},
    ai::{Mode, Provider},
};

use crate::{ai::Usage, package::Package};

/// O `agent.json`: o pacote sem as skills, mais o que este lugar sabe dele.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Installed {
    pub slug: String,
    pub skill_names: Vec<String>,
    pub installed_at: i64,
    pub updated_at: i64,
    /// O nome da tarefa agendada; vazio quando só roda a pedido.
    pub task: String,
    #[serde(flatten)]
    pub package: Package,
}

/// Uma execução gravada em `runs/`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlaceRun {
    pub id: String,
    pub at: i64,
    pub ended_at: i64,
    pub trigger: String,
    pub status: RunStatus,
    pub verdict: Option<Verdict>,
    pub attempts: u32,
    pub check: Option<CheckResult>,
    pub summary: String,
    pub error: String,
    pub text: String,
    /// As lições de todos os turnos, não só do último.
    pub lessons: Vec<String>,
    pub suggestion: String,
    pub usage: Option<Usage>,
    pub provider: Provider,
    pub model: String,
    pub hash: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Brief {
    pub id: String,
    pub at: i64,
    pub ended_at: i64,
    pub status: RunStatus,
    pub summary: String,
    pub error: String,
}

impl From<&PlaceRun> for Brief {
    fn from(r: &PlaceRun) -> Self {
        let r = r.clone();
        Self {
            id: r.id,
            at: r.at,
            ended_at: r.ended_at,
            status: r.status,
            summary: r.summary,
            error: r.error,
        }
    }
}

/// O que está rodando agora (`running.json`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Running {
    pub pid: u32,
    pub at: i64,
    pub run_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub slug: String,
    pub vesta_id: String,
    pub name: String,
    pub provider: Provider,
    pub model: String,
    pub mode: Mode,
    pub schedule: Schedule,
    pub hash: String,
    pub installed_at: i64,
    pub updated_at: i64,
    pub task: String,
    pub running: Option<Running>,
    pub last: Option<Brief>,
    pub runs: usize,
}

#[derive(Debug, Serialize)]
pub struct Install {
    pub slug: String,
    pub hash: String,
    pub task: String,
    pub updated: bool,
}

pub(crate) fn read_json<T: DeserializeOwned>(file: &Path) -> Option<T> {
    serde_json::from_str(&fs::read_to_string(file).ok()?).ok()
}

/// Grava num arquivo ao lado e renomeia: quem lê nunca vê um JSON pela metade.
pub(crate) fn write_json<T: Serialize>(file: &Path, value: &T) -> Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut temp = file.as_os_str().to_owned();
    temp.push(format!(".{}.tmp", std::process::id()));
    fs::write(&temp, serde_json::to_string_pretty(value)?)?;
    fs::rename(&temp, file).with_context(|| format!("Não deu para gravar {}", file.display()))
}
