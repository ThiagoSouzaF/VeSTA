//! Conectar uma VPS: os passos, cada um com o comando que representa, e o lugar que fica gravado.

use std::collections::HashMap;

use anyhow::{Result, bail};
use serde_json::{Map, Value, json};
use vesta_contract::{ai::Provider, new_id, now, places::*};

use crate::{Ctx, remote::Remote, saved::Place, sync};

const PROBE: &str = r#"echo "home=$HOME"
echo "user=$(id -un 2>/dev/null)"
echo "uname=$(uname -s 2>/dev/null) $(uname -m 2>/dev/null)"
if [ -r /etc/os-release ]; then (. /etc/os-release; echo "distro=$PRETTY_NAME"); fi
echo "node=$(command -v node)"
if command -v node >/dev/null 2>&1; then echo "nodever=$(node --version)"; fi
echo "path=$PATH"
for a in claude codex opencode; do echo "ai.$a=$(command -v $a)"; done
if command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1; then echo systemd=1; fi
if command -v loginctl >/dev/null 2>&1; then echo "linger=$(loginctl show-user "$(id -un)" -p Linger --value 2>/dev/null)"; fi"#;
const MIN_NODE: u32 = 18;
/// As IAs que existem fora do Windows.
const THERE: [Provider; 3] = [Provider::Claude, Provider::Codex, Provider::OpenCode];

/// O que a máquina tem; `problem` diz por que ela não serve.
#[derive(Debug, Default)]
pub struct Probe {
    pub home: String,
    pub user: String,
    pub os: String,
    pub kind: String,
    pub node: String,
    pub node_version: String,
    pub path: String,
    pub ais: Map<String, Value>,
    pub scheduler: String,
    pub linger: Option<bool>,
    pub problem: String,
}

pub fn read_probe(out: &str) -> Probe {
    let kv: HashMap<&str, &str> =
        out.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim(), v.trim())).collect();
    let get = |key: &str| kv.get(key).copied().unwrap_or_default().to_owned();
    let (home, node, version) = (get("home"), get("node"), get("nodever"));
    let major: u32 =
        version.trim_start_matches('v').split('.').next().and_then(|n| n.parse().ok()).unwrap_or(0);
    let os = [get("distro"), get("uname")].into_iter().find(|s| !s.is_empty()).unwrap_or("Linux".into());
    let scheduler = if get("systemd") == "1" { "systemd" } else { "none" };
    let ais = THERE
        .iter()
        .map(|p| (p.id(), get(&format!("ai.{}", p.id()))))
        .filter(|(_, exe)| !exe.is_empty())
        .map(|(id, exe)| (id.to_owned(), json!({ "exe": exe })))
        .collect();
    let problem = if home.is_empty() {
        "O servidor não disse qual é a pasta do usuário".into()
    } else if node.is_empty() {
        format!("Node não encontrado no servidor (instale o Node {MIN_NODE} ou mais)")
    } else if major < MIN_NODE {
        format!("Node {version} é antigo: precisa do {MIN_NODE} ou mais")
    } else {
        String::new()
    };
    let agenda = if scheduler == "systemd" { "systemd" } else { "sem agendador" };
    Probe {
        home,
        user: get("user"),
        kind: format!("{os} · {agenda}"),
        os,
        node,
        node_version: version,
        path: get("path"),
        ais,
        scheduler: scheduler.into(),
        linger: Some(get("linger")).filter(|l| !l.is_empty()).map(|l| l == "yes"),
        problem,
    }
}

pub async fn probe(remote: &Remote) -> Result<Probe> {
    Ok(read_probe(&remote.command(PROBE).await?.out))
}

struct Steps {
    plan: [(&'static str, String); 5],
    done: Vec<Step>,
}

impl Steps {
    fn add(&mut self, i: usize, status: StepStatus, detail: impl Into<String>) {
        let (label, command) = self.plan[i].clone();
        self.done.push(Step { label: label.into(), command, status, detail: detail.into() });
    }

    fn failed(mut self, i: usize, why: impl Into<String>) -> Connected {
        self.add(i, StepStatus::Error, why);
        Connected { steps: self.done, place: None }
    }
}

pub async fn connect(ctx: &Ctx, ConnectPlace { name, host, port }: ConnectPlace) -> Result<Connected> {
    let target = Target::new(&host, port)?;
    let mut steps = Steps { plan: connect_plan(&target.host, target.port), done: Vec::new() };
    let mut remote =
        Remote { ssh: ctx.ssh.clone(), target: target.clone(), home: String::new(), node: "node".into() };
    let mut info = match probe(&remote).await {
        Ok(info) => info,
        Err(e) => return Ok(steps.failed(0, e.to_string())),
    };
    steps.add(0, StepStatus::Ok, info.os.clone());
    if !info.problem.is_empty() {
        return Ok(steps.failed(1, info.problem));
    }
    steps.add(1, StepStatus::Ok, info.node_version.clone());

    remote.home = format!("{}/.vesta-agents", info.home);
    remote.node.clone_from(&info.node);
    let installed = async {
        let runner = remote.write_runner(env!("CARGO_PKG_VERSION")).await?;
        remote.configure(&info.ais, &info.scheduler, &info.path).await?;
        anyhow::Ok(runner)
    };
    let runner = match installed.await {
        Ok(runner) => runner,
        Err(e) => return Ok(steps.failed(2, e.to_string())),
    };
    steps.add(2, StepStatus::Ok, format!("versão {}", runner.version));
    linger(&remote, &mut info, &mut steps).await?;
    let found: Vec<String> = THERE
        .iter()
        .map(|p| format!("{} {}", p.id(), if info.ais.contains_key(p.id()) { "✓" } else { "—" }))
        .collect();
    let status = if info.ais.is_empty() { StepStatus::Warn } else { StepStatus::Ok };
    steps.add(4, status, format!("{} · drael só no Windows", found.join(" · ")));

    let same = ctx.all()?.into_iter().find(|p| p.host == target.host && p.port == target.port);
    let label: String = name.trim().chars().take(40).collect();
    let id = same.as_ref().map_or_else(|| format!("vps-{}", &new_id()[..8]), |p| p.id.clone());
    let turn = ctx.turn_of(&id);
    let _turn = turn.lock().await;
    let place = Place {
        id: id.clone(),
        name: match label.is_empty() {
            true => target.host.rsplit('@').next().unwrap_or_default().into(),
            false => label,
        },
        host: target.host,
        port: target.port,
        home: remote.home,
        node: info.node,
        path: info.path,
        os: info.os,
        kind: info.kind,
        scheduler: info.scheduler,
        linger: info.linger,
        user: info.user,
        ais: info.ais,
        runner: Some(runner),
        online: Some(true),
        seen: Some(now()),
        error: String::new(),
        ..same.unwrap_or_default()
    };
    ctx.save(&place)?;
    sync::vps(ctx, &id).await;
    ctx.changed();
    Ok(Connected { steps: steps.done, place: Some(id) })
}

/// Sem linger, o systemd para os horários da pessoa quando ela sai.
async fn linger(remote: &Remote, info: &mut Probe, steps: &mut Steps) -> Result<()> {
    if info.scheduler != "systemd" {
        steps.add(3, StepStatus::Warn, "Sem systemd: os agents só rodam quando você pedir");
    } else if info.linger != Some(false) {
        steps.add(3, StepStatus::Ok, "já ligado");
    } else {
        let output = remote.command("loginctl enable-linger \"$(id -un)\"").await;
        match output {
            Ok(o) if o.code == Some(0) => {
                steps.add(3, StepStatus::Ok, "ligado agora");
                info.linger = Some(true);
            }
            Ok(_) => {
                let command = &steps.plan[3].1;
                let hint = format!("Não deu sem sudo. Rode lá: sudo {command}");
                steps.add(3, StepStatus::Warn, hint);
            }
            Err(e) => bail!(e),
        }
    }
    Ok(())
}
