//! Este PC: o que o executor precisa antes de instalar e o "Rodar agora" solto do VeSTA.

use std::process::Stdio;

use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use vesta_contract::ai::Connections;

use crate::Ctx;

/// Cada IA como o VeSTA a achou, e como o Agendador chama o executor.
pub async fn prepare(ctx: &Ctx) -> Result<()> {
    let ais: Map<String, Value> = ctx
        .hub
        .ask(Connections::default())
        .await?
        .into_iter()
        .filter_map(|c| Some((c.provider.id().to_owned(), json!({ "exe": c.exe? }))))
        .collect();
    let (exe, args) = &ctx.launcher;
    let config = json!({ "ais": ais, "launcher": { "exe": exe, "args": args } });
    ctx.pc.set_config(serde_json::from_value(config)?)
}

/// Continua mesmo que o VeSTA feche, como quando o Agendador o chama.
pub fn start(ctx: &Ctx, slug: &str) -> Result<()> {
    let (exe, args) = &ctx.launcher;
    vesta_proc::command(exe)
        .args(args)
        .args(["run", slug, "--trigger", "manual", "--home"])
        .arg(&ctx.pc.home)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("Não deu para iniciar o executor")?;
    Ok(())
}
