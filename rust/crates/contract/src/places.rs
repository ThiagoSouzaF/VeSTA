//! Onde rodam: os lugares em que um agent roda com o VeSTA fechado, este PC (`pc`) e cada VPS alcançada por SSH.
//! Os nomes dos campos são os do app antigo: os lugares importados abrem sem conversão.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use crate::teams::HERE;
use crate::{
    Extra,
    agents::{CheckResult, RunStatus, Schedule, Verdict},
    ai::{Mode, Provider},
    request,
};

/// Começo de todo erro de um lugar que não respondeu: quem pede espera em vez de desistir.
pub const OFFLINE: &str = "Sem conexão";

/// Para onde o `ssh` vai: `usuario@servidor` (ou um nome do `~/.ssh/config`) e a porta.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub port: u16,
}

impl Target {
    /// Recusa o que o `ssh` poderia ler como opção. Porta 0 é a padrão.
    pub fn new(host: &str, port: u16) -> Result<Self> {
        let host = host.trim();
        let word = |s: &str| {
            s.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        };
        let address = |s: &str| {
            s.strip_prefix('[').and_then(|s| s.strip_suffix(']')).is_some_and(|ip| {
                !ip.is_empty() && ip.chars().all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
            })
        };
        let (user, name) = host.split_once('@').map_or((None, host), |(u, n)| (Some(u), n));
        if !user.is_none_or(word) || !(word(name) || address(name)) {
            bail!("Endereço inválido: use usuario@servidor (ou um nome do ~/.ssh/config)");
        }
        Ok(Self { host: host.into(), port: if port == 0 { 22 } else { port } })
    }

    /// O que a pessoa digitaria para fazer o mesmo à mão.
    pub fn ssh_line(&self) -> String {
        let port =
            if self.port == 22 || self.port == 0 { String::new() } else { format!("-p {} ", self.port) };
        format!("ssh {port}{}", self.host)
    }
}

/// Os passos de conectar uma VPS, cada um com o comando que representa: a tela mostra antes e o serviço relata depois.
pub fn connect_plan(host: &str, port: u16) -> [(&'static str, String); 5] {
    let host = if host.trim().is_empty() { "usuario@servidor" } else { host.trim() };
    let user = host.split_once('@').map_or("$USER", |(user, _)| user);
    let ssh = Target { host: host.into(), port }.ssh_line();
    [
        ("Conectar", format!("{ssh} \"uname -a\"")),
        ("Node 18 ou mais", "node --version".into()),
        ("Instalar o executor na pasta padrão", "~/.vesta-agents/runner/".into()),
        ("Agendador sem login aberto", format!("loginctl enable-linger {user}")),
        ("Procurar as IAs", "command -v claude codex opencode".into()),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepStatus {
    Ok,
    Warn,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub label: String,
    pub command: String,
    pub status: StepStatus,
    pub detail: String,
}

/// `place`: o id do lugar quando deu certo. Os passos vêm nos dois casos.
#[derive(Clone, Debug, Default)]
pub struct Connected {
    pub steps: Vec<Step>,
    pub place: Option<String>,
}

/// O executor que um lugar tem.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunnerInfo {
    pub version: String,
    pub hash: String,
    pub at: i64,
}

/// Um agent como o executor de um lugar o lista.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlaceAgent {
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
    /// A tarefa agendada; vazio quando só roda a pedido.
    pub task: String,
    pub running: Option<PlaceRunning>,
    pub last: Option<PlaceLast>,
    pub runs: usize,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaceRunning {
    pub at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlaceLast {
    pub id: String,
    pub at: i64,
    pub ended_at: Option<i64>,
    pub status: RunStatus,
    pub summary: Option<String>,
    pub error: Option<String>,
}

/// Uma execução gravada num lugar.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlaceRun {
    pub id: String,
    pub at: i64,
    pub ended_at: Option<i64>,
    pub trigger: String,
    pub status: RunStatus,
    pub verdict: Option<Verdict>,
    pub attempts: Option<u32>,
    pub check: Option<CheckResult>,
    pub summary: Option<String>,
    pub error: Option<String>,
    pub text: Option<String>,
    pub lessons: Option<Vec<String>>,
}

/// Como um agent está num lugar (`Agent::places[id do lugar]`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentPlace {
    pub slug: String,
    pub hash: String,
    pub at: i64,
    pub task: Option<String>,
    /// Desde quando roda.
    pub running: Option<i64>,
    pub outdated: bool,
    /// Por que a atualização sozinha não saiu.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_error: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Uma IA num lugar. `note`: por que não pode estar lá.
#[derive(Clone, Debug)]
pub struct PlaceAi {
    pub provider: Provider,
    pub installed: bool,
    pub note: String,
}

#[derive(Clone, Debug)]
pub struct PlaceAgentView {
    pub listed: PlaceAgent,
    /// `None`: o agent já não existe no VeSTA.
    pub agent: Option<String>,
    pub outdated: bool,
    pub next: Option<i64>,
}

#[derive(Clone, Debug, Default)]
pub struct PlaceView {
    pub id: String,
    pub name: String,
    pub kind: String,
    /// `windows`, `systemd` ou `none`.
    pub scheduler: String,
    pub home: String,
    /// `None` neste PC.
    pub target: Option<Target>,
    pub linger: Option<bool>,
    pub online: bool,
    pub seen: Option<i64>,
    pub error: String,
    /// Quando a lista de agents foi lida.
    pub read_at: Option<i64>,
    /// As mudanças vão sozinhas (vale para todos os lugares).
    pub auto: bool,
    pub runner: Option<RunnerInfo>,
    pub runner_outdated: bool,
    pub ais: Vec<PlaceAi>,
    /// Para fazer à mão o que o VeSTA faz.
    pub commands: Vec<String>,
    pub agents: Vec<PlaceAgentView>,
}

/// O que as equipes precisam saber de um lugar.
#[derive(Clone, Debug, Default)]
pub struct PlaceBrief {
    pub id: String,
    pub name: String,
    pub online: bool,
    /// O executor é o desta versão e conhece os turnos de equipe.
    pub runner_ready: bool,
    pub ais: Vec<Provider>,
}

/// Um turno de um membro de equipe: uma chamada de IA lá, solta da sessão SSH.
#[derive(Clone, Debug, Default, Serialize)]
pub struct JobSpec {
    pub id: String,
    pub provider: Provider,
    pub model: String,
    pub mode: Mode,
    pub prompt: String,
    /// `<equipe>/<membro>`, a pasta dele lá.
    pub folder: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    #[default]
    Running,
    Done,
    Lost,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct JobUsage {
    pub input: u64,
    pub cached: u64,
    pub output: u64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct JobResult {
    /// `ok` ou `error`.
    pub status: String,
    pub text: String,
    pub error: String,
    pub usage: Option<JobUsage>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Job {
    pub id: String,
    pub state: JobState,
    pub result: Option<JobResult>,
}

/// Os lugares, este PC primeiro. Lê este PC na hora e manda ler as VPS que já passaram do tempo.
pub struct Places;
pub struct ConnectPlace {
    pub name: String,
    pub host: String,
    pub port: u16,
}
/// Lê o lugar de novo agora (numa VPS, também as IAs instaladas).
pub struct RefreshPlace(pub String);
/// Tira os agents de lá e esquece a VPS. Devolve quantos não saíram.
pub struct ForgetPlace(pub String);
/// Uma resposta por agent: `Some` é por que aquele não foi.
pub struct InstallAgents {
    pub place: String,
    pub agents: Vec<String>,
}
/// Nos três pedidos abaixo e em [`PlaceRuns`], `place: None` é o primeiro em que o agent está instalado.
pub struct UpdateInstall {
    pub agent: String,
    pub place: Option<String>,
}
pub struct RemoveInstall {
    pub agent: String,
    pub place: Option<String>,
}
/// Começa uma execução lá, solta do VeSTA.
pub struct RunAtPlace {
    pub agent: String,
    pub place: Option<String>,
}
pub struct PlaceRuns {
    pub agent: String,
    pub place: Option<String>,
}
pub struct UpdateRunner(pub String);
/// Reinstala tudo que ficou antigo (num lugar ou em todos). Devolve (atualizados, que falharam).
pub struct UpdateAllInstalls(pub Option<String>);
/// Liga ou desliga "as mudanças vão sozinhas".
pub struct SetPlacesAuto(pub bool);

pub struct PlaceBriefs;
pub struct StartJob {
    pub place: String,
    pub job: JobSpec,
}
pub struct PlaceJobs(pub String);
pub struct StopJob {
    pub place: String,
    pub id: String,
}
pub struct ClearJob {
    pub place: String,
    pub id: String,
}

/// Atendido pelos agents, donos do diário: grava como o agent está no lugar; `None` tira.
pub struct SetAgentPlace {
    pub agent: String,
    pub place: String,
    pub install: Option<Value>,
}
/// Também dos agents: uma execução que rodou lá entra no diário.
pub struct ImportPlaceRun {
    pub agent: String,
    pub place: String,
    pub run: PlaceRun,
}

request! {
    Places => Vec<PlaceView>;
    ConnectPlace => Connected;
    RefreshPlace => ();
    ForgetPlace => usize;
    InstallAgents => Vec<(String, Option<String>)>;
    UpdateInstall => ();
    RemoveInstall => ();
    RunAtPlace => ();
    PlaceRuns => Vec<PlaceRun>;
    UpdateRunner => ();
    UpdateAllInstalls => (usize, usize);
    SetPlacesAuto => ();
    PlaceBriefs => Vec<PlaceBrief>;
    StartJob => ();
    PlaceJobs => Vec<Job>;
    StopJob => ();
    ClearJob => ();
    SetAgentPlace => ();
    ImportPlaceRun => ();
}
