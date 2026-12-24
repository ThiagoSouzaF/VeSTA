//! Uma VPS: o executor de lá chamado por SSH. As respostas são o mesmo JSON do executor deste PC.

use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use serde_json::{Map, Value, json};
use vesta_contract::places::{Job, JobSpec, PlaceRun, RunnerInfo, Target};

use crate::{
    runner_files,
    ssh::{Offline, Output, Ssh, quote},
};

const SHORT: Duration = Duration::from_secs(30);
const LONG: Duration = Duration::from_secs(60);

pub struct Remote {
    pub ssh: Ssh,
    pub target: Target,
    pub home: String,
    pub node: String,
}

fn online(output: Output) -> Result<Output> {
    if output.offline() {
        return Err(Offline(output.error()).into());
    }
    Ok(output)
}

impl Remote {
    async fn sh(&self, script: &str, stdin: &[u8], limit: Duration) -> Result<Output> {
        online(self.ssh.sh(&self.target, script, stdin, limit).await)
    }

    pub fn runner_file(&self) -> String {
        format!("{}/runner/vesta-agent.cjs", self.home)
    }

    fn line(&self, args: &[&str]) -> String {
        let runner = self.runner_file();
        let mut words = vec![quote(&self.node), quote(&runner)];
        words.extend(args.iter().map(|a| quote(a)));
        words.extend(["--home".into(), quote(&self.home)]);
        words.join(" ")
    }

    async fn cli(&self, args: &[&str], stdin: &[u8], limit: Duration) -> Result<Value> {
        let output = self.sh(&self.line(args), stdin, limit).await?;
        let reply: Value = serde_json::from_str(&output.out).map_err(|_| anyhow!(output.error()))?;
        if let Some(error) = reply.get("error").and_then(Value::as_str) {
            bail!("{error}");
        }
        Ok(reply)
    }

    pub async fn list(&self) -> Result<Vec<Value>> {
        Ok(serde_json::from_value(self.cli(&["list"], &[], SHORT).await?)?)
    }

    pub async fn runs(&self, slug: &str, n: usize) -> Result<Vec<PlaceRun>> {
        let reply = self.cli(&["runs", slug, "--n", &n.to_string()], &[], SHORT).await?;
        Ok(serde_json::from_value(reply)?)
    }

    pub async fn install(&self, package: &Value) -> Result<Value> {
        self.cli(&["install", "-"], package.to_string().as_bytes(), LONG).await
    }

    pub async fn remove(&self, slug: &str) -> Result<()> {
        self.cli(&["remove", slug], &[], SHORT).await.map(drop)
    }

    /// Solta da sessão SSH, para continuar depois que ela fecha.
    pub async fn start(&self, slug: &str) -> Result<()> {
        let run = self.line(&["run", slug, "--trigger", "manual"]);
        let output = self.sh(&format!("nohup {run} </dev/null >/dev/null 2>&1 &"), &[], SHORT).await?;
        if output.code != Some(0) {
            bail!("{}", output.error());
        }
        Ok(())
    }

    /// O que o executor de lá precisa: cada IA achada, como o agendador o chama e o PATH de quem entra.
    pub async fn configure(&self, ais: &Map<String, Value>, scheduler: &str, path: &str) -> Result<()> {
        let launcher = json!({ "exe": self.node, "args": [self.runner_file()] });
        let config = json!({ "ais": ais, "launcher": launcher, "scheduler": scheduler, "path": path });
        self.cli(&["config", "-"], config.to_string().as_bytes(), SHORT).await.map(drop)
    }

    pub async fn write_runner(&self, version: &str) -> Result<RunnerInfo> {
        let script = runner_files::writer(&self.home, &self.node, version);
        let output = self.sh(&format!("{} -", quote(&self.node)), script.as_bytes(), LONG).await?;
        let last = output.out.trim().lines().last().unwrap_or_default();
        serde_json::from_str(last).map_err(|_| anyhow!(output.error()))
    }

    /// O código e a saída de um comando qualquer lá.
    pub async fn command(&self, script: &str) -> Result<Output> {
        self.sh(script, &[], SHORT).await
    }

    pub async fn start_job(&self, job: &JobSpec) -> Result<()> {
        self.cli(&["job", "-"], json!(job).to_string().as_bytes(), SHORT).await.map(drop)
    }

    pub async fn jobs(&self) -> Result<Vec<Job>> {
        Ok(serde_json::from_value(self.cli(&["jobs"], &[], SHORT).await?)?)
    }

    pub async fn stop_job(&self, id: &str) -> Result<()> {
        self.cli(&["job-stop", id], &[], SHORT).await.map(drop)
    }

    pub async fn clear_job(&self, id: &str) -> Result<()> {
        self.cli(&["job-clear", id], &[], SHORT).await.map(drop)
    }
}
