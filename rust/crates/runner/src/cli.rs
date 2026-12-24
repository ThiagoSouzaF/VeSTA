//! `vesta.exe --vesta-agent <comando> --home <pasta>`: os mesmos comandos e saídas JSON do executor em Node.

use std::{
    collections::HashMap,
    fs,
    io::{self, Read, Write},
    path::PathBuf,
};

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::{FORMAT, Package, Runner, default_home};

const USAGE: &str = "Uso: vesta-agent status | list | install <pacote.json> | config <json> | remove <agent> | run <agent> | runs <agent> [--home pasta]";

struct Args {
    positional: Vec<String>,
    options: HashMap<String, String>,
}

fn parse(args: Vec<String>) -> Args {
    let mut parsed = Args { positional: Vec::new(), options: HashMap::new() };
    let mut args = args.into_iter().peekable();
    while let Some(arg) = args.next() {
        match arg.strip_prefix("--") {
            Some(name) => {
                let value = args.next_if(|v| !v.starts_with("--")).unwrap_or_default();
                parsed.options.insert(name.into(), value);
            }
            None => parsed.positional.push(arg),
        }
    }
    parsed
}

/// O JSON de um arquivo, ou da entrada quando o argumento é "-".
fn input(arg: &str) -> Result<Value> {
    let text = if arg == "-" {
        let mut text = String::new();
        io::stdin().read_to_string(&mut text)?;
        text
    } else {
        fs::read_to_string(arg).with_context(|| format!("Não deu para ler {arg}"))?
    };
    serde_json::from_str(&text).context("JSON inválido")
}

fn package(value: Value) -> Result<Package> {
    anyhow::ensure!(value["format"] == FORMAT, "Pacote de agent em formato desconhecido");
    serde_json::from_value(value).context("Pacote de agent incompleto")
}

/// `None`: não é um comando.
async fn command(runner: &Runner, args: &Args) -> Result<Option<Value>> {
    let arg = args.positional.get(1).map(String::as_str).unwrap_or_default();
    let option = |name: &str| args.options.get(name).map(String::as_str).filter(|v| !v.is_empty());
    Ok(Some(match args.positional.first().map(String::as_str).unwrap_or_default() {
        "status" => runner.status(),
        "list" => serde_json::to_value(runner.list())?,
        "install" => serde_json::to_value(runner.install(package(input(arg)?)?).await?)?,
        "config" => {
            runner.set_config(serde_json::from_value(input(arg)?).context("A configuração é um objeto")?)?;
            runner.status()
        }
        "remove" => {
            runner.remove(arg).await?;
            json!({ "slug": arg, "removed": true })
        }
        "run" => runner.run(arg, option("trigger").unwrap_or("schedule")).await?,
        "runs" => {
            let n = option("n").and_then(|n| n.parse().ok()).unwrap_or(30);
            serde_json::to_value(runner.runs(arg, n)?)?
        }
        _ => return Ok(None),
    }))
}

/// Sem terminal (app de janela chamado pelo agendador) escrever falha; não há a quem avisar.
fn print(text: &str) {
    let _ = writeln!(io::stdout(), "{text}");
}

/// Devolve o código de saída: 0 certo, 1 erro, 2 comando desconhecido.
pub fn main(args: Vec<String>) -> i32 {
    let args = parse(args);
    let home = args.options.get("home").filter(|h| !h.is_empty()).map_or_else(default_home, PathBuf::from);
    let runner = Runner::new(home);
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("Não deu para iniciar o executor")
        .and_then(|runtime| runtime.block_on(command(&runner, &args)));
    match result {
        Ok(Some(value)) => {
            print(&format!("{value:#}"));
            0
        }
        Ok(None) => {
            print(USAGE);
            if args.positional.is_empty() { 0 } else { 2 }
        }
        Err(e) => {
            print(&format!("{:#}", json!({ "error": format!("{e:#}") })));
            1
        }
    }
}
