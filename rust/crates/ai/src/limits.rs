//! As janelas do plano (5 horas, semanal...) que cada IA informa.

use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use chrono::DateTime;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use vesta_contract::{ai::Provider, usage::Window};
use vesta_proc::Job;

use crate::{command::codex::PRIVATE_ARGS, locate::locate};

fn window(id: impl Into<String>, label: String, utilization: Option<f64>, resets_at: Option<i64>) -> Window {
    Window { id: id.into(), label, utilization, resets_at, duration_mins: None }
}

/// Uso de 0 a 1 e reinício em milissegundos; a CLI manda em segundos, milissegundos ou ISO.
fn claude_window(info: &Value) -> Option<(Option<f64>, Option<i64>)> {
    let pick = |keys: &[&str]| keys.iter().map(|k| &info[*k]).find(|v| !v.is_null());
    let number = |v: &Value| v.as_f64().or_else(|| v.as_str()?.parse().ok()).filter(|n: &f64| n.is_finite());
    let utilization = pick(&["utilization", "used_percentage", "usedPercentage", "usedPercent", "percent"])
        .and_then(number)
        .map(|u| if u > 1.0 { u / 100.0 } else { u }.clamp(0.0, 1.0));
    let resets_at = pick(&["resetsAt", "resets_at", "resetAt", "reset_at", "resetsAtMs"]).and_then(|v| {
        let millis = |n: f64| if n < 1e11 { (n * 1000.0).round() } else { n } as i64;
        number(v)
            .map(millis)
            .or_else(|| Some(DateTime::parse_from_rfc3339(v.as_str()?).ok()?.timestamp_millis()))
    });
    (utilization.is_some() || resets_at.is_some()).then_some((utilization, resets_at))
}

/// 0 = janela de 5 horas, 1 = semanal.
fn slot(name: &str) -> Option<usize> {
    let name = name.to_lowercase();
    if name.contains('5') || name.contains("five") {
        Some(0)
    } else if name.contains('7') || name.contains("seven") || name.contains("week") {
        Some(1)
    } else {
        None
    }
}

/// O `rate_limit_info` do Claude.
pub(crate) fn claude_windows(info: &Value) -> Vec<Window> {
    let mut found = [None, None];
    let mut put = |name: &str, value: &Value| {
        if let (Some(i), Some(w)) = (slot(name), claude_window(value)) {
            found[i] = Some(w);
        }
    };
    let all = ["unifiedWindows", "unified_windows", "windows"].into_iter().find_map(|k| info[k].as_object());
    for (name, value) in all.into_iter().flatten() {
        put(name, value);
    }
    for name in ["five_hour", "fiveHour", "seven_day", "sevenDay"] {
        if info[name].is_object() {
            put(name, &info[name]);
        }
    }
    // A janela do nível de cima só preenche o que falta: costuma vir sem o uso.
    let kind = ["rateLimitType", "rate_limit_type"].into_iter().find_map(|k| info[k].as_str());
    if let (Some(i), Some(w)) = (kind.and_then(slot), claude_window(info)) {
        found[i].get_or_insert(w);
    }
    let meta = [("five_hour", "Janela de 5 horas", 300), ("seven_day", "Janela semanal", 10080)];
    meta.into_iter()
        .zip(found)
        .filter_map(|((id, label, mins), found)| {
            let (utilization, resets_at) = found?;
            Some(Window { duration_mins: Some(mins), ..window(id, label.into(), utilization, resets_at) })
        })
        .collect()
}

pub(crate) fn window_label(mins: Option<i64>) -> String {
    let Some(mins) = mins.filter(|m| *m != 0) else { return "Janela".into() };
    let plural = |n: i64, one: &str, many: &str| format!("Janela de {n} {}", if n == 1 { one } else { many });
    if mins == 10080 {
        "Janela semanal".into()
    } else if mins >= 1440 && mins % 1440 == 0 {
        plural(mins / 1440, "dia", "dias")
    } else if mins >= 60 && mins % 60 == 0 {
        plural(mins / 60, "hora", "horas")
    } else {
        format!("Janela de {mins} min")
    }
}

fn snapshot(snapshot: &Value, extra: Option<&str>, windows: &mut Vec<Window>) {
    let name = snapshot["limitName"].as_str().filter(|_| extra.is_some());
    for slot in ["primary", "secondary"] {
        let w = &snapshot[slot];
        let Some(used) = w["usedPercent"].as_f64() else { continue };
        let mins = w["windowDurationMins"].as_i64().filter(|m| *m > 0);
        let reset = w["resetsAt"].as_f64().filter(|r| *r > 0.0).map(|r| (r * 1000.0).round() as i64);
        let id = match extra {
            Some(id) => format!("{}:{slot}", snapshot["limitId"].as_str().unwrap_or(id)),
            None => slot.into(),
        };
        let prefix = name.map(|n| format!("{n} · ")).unwrap_or_default();
        let label = format!("{prefix}{}", window_label(mins));
        let utilization = Some((used / 100.0).clamp(0.0, 1.0));
        windows.push(Window { duration_mins: mins, ..window(id, label, utilization, reset) });
    }
}

/// Resposta de `account/rateLimits/read` (ou o aviso de atualização): o limite principal e os nomeados.
pub(crate) fn codex_windows(result: &Value) -> (Vec<Window>, Option<String>) {
    let main = &result["rateLimits"];
    let mut windows = Vec::new();
    snapshot(main, None, &mut windows);
    for (id, extra) in result["rateLimitsByLimitId"].as_object().into_iter().flatten() {
        if main["limitId"].as_str() != Some(id) && extra.is_object() {
            snapshot(extra, Some(id), &mut windows);
        }
    }
    (windows, main["planType"].as_str().map(Into::into))
}

/// Lê as janelas do Codex sem precisar de um chat: abre um app-server, pergunta e encerra.
pub(crate) async fn codex_rate_limits() -> Result<(Vec<Window>, Option<String>)> {
    let exe = locate(Provider::Codex).context("Codex não encontrado")?;
    let mut args = vec!["app-server".to_string()];
    args.extend(PRIVATE_ARGS.map(String::from));
    read(&exe.to_string_lossy(), &args, Duration::from_secs(8)).await
}

async fn read(exe: &str, args: &[String], timeout: Duration) -> Result<(Vec<Window>, Option<String>)> {
    let mut child = vesta_proc::command(exe)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .context("Não deu para abrir o Codex")?;
    let job = Job::of(&child).ok();
    let mut input = child.stdin.take().expect("stdin foi pedido");
    let mut lines = BufReader::new(child.stdout.take().expect("stdout foi pedido")).lines();
    let talk = async {
        let client = json!({ "name": "vesta", "title": "VeSTA", "version": env!("CARGO_PKG_VERSION") });
        let hello = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "clientInfo": client, "capabilities": null } });
        input.write_all(format!("{hello}\n").as_bytes()).await?;
        while let Some(line) = lines.next_line().await? {
            let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
            if !message["method"].is_null() {
                continue;
            }
            if message["id"] == 1 {
                let ready = json!({ "jsonrpc": "2.0", "method": "initialized" });
                let ask = json!({ "jsonrpc": "2.0", "id": 2, "method": "account/rateLimits/read" });
                input.write_all(format!("{ready}\n{ask}\n").as_bytes()).await?;
            } else if message["id"] == 2 {
                if message["error"].is_object() {
                    let why = message["error"]["message"].as_str();
                    return Err(anyhow!("{}", why.unwrap_or("Não foi possível ler os limites do Codex")));
                }
                return Ok(codex_windows(&message["result"]));
            }
        }
        Err(anyhow!("O Codex encerrou ao iniciar"))
    };
    let result = tokio::time::timeout(timeout, talk).await;
    if let Some(job) = job {
        job.kill();
    }
    let _ = child.start_kill();
    result.map_err(|_| anyhow!("O Codex demorou para responder"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_codex_snapshot_is_normalized() {
        let (windows, plan) = codex_windows(&json!({
            "rateLimits": { "limitId": "codex", "planType": "plus",
                "primary": { "usedPercent": 25, "windowDurationMins": 300, "resetsAt": 1800000000 },
                "secondary": { "usedPercent": 140, "windowDurationMins": 10080, "resetsAt": null } },
            "rateLimitsByLimitId": { "codex": { "limitId": "codex" }, "codex_spark": { "limitName": "GPT-5 Spark",
                "primary": { "usedPercent": 5, "windowDurationMins": 90, "resetsAt": 1800000100 },
                "secondary": null } }
        }));
        assert_eq!(plan.as_deref(), Some("plus"));
        assert_eq!(windows.len(), 3);
        let first = &windows[0];
        assert_eq!((first.id.as_str(), first.label.as_str()), ("primary", "Janela de 5 horas"));
        assert_eq!((first.utilization, first.resets_at), (Some(0.25), Some(1_800_000_000_000)));
        assert_eq!((windows[1].utilization, windows[1].resets_at), (Some(1.0), None));
        assert_eq!(windows[2].id, "codex_spark:primary");
        assert_eq!(windows[2].label, "GPT-5 Spark · Janela de 90 min");
        assert!(codex_windows(&Value::Null).0.is_empty());
        assert_eq!(window_label(Some(1440)), "Janela de 1 dia");
        assert_eq!(window_label(Some(60)), "Janela de 1 hora");
    }

    #[test]
    fn claude_windows_accept_seconds_percent_and_fill_only_gaps() {
        let windows = claude_windows(&json!({
            "windows": { "five_hour": { "used_percentage": 30, "resets_at": 1800000000 } },
            "rateLimitType": "seven_day", "resetsAt": "2027-01-15T08:00:00Z"
        }));
        assert_eq!(windows[0].utilization, Some(0.3));
        assert_eq!(windows[0].resets_at, Some(1_800_000_000_000));
        assert_eq!((windows[1].id.as_str(), windows[1].utilization), ("seven_day", None));
        assert_eq!(windows[1].resets_at, Some(1_800_000_000_000));
    }

    fn fake(body: &str) -> (tempfile::TempDir, Vec<String>) {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("fake.js");
        let code = format!(
            "require('readline').createInterface({{input:process.stdin}}).on('line',(l)=>{{const m=JSON.parse(l);{body}}});"
        );
        std::fs::write(&script, code).unwrap();
        let args = vec![script.to_string_lossy().into_owned()];
        (dir, args)
    }

    #[tokio::test]
    async fn the_probe_asks_the_app_server_and_reports_errors_and_silence() {
        let hello = "if(m.method==='initialize')console.log(JSON.stringify({id:m.id,result:{}}));";
        let (_a, args) = fake(&format!(
            "{hello}if(m.method==='account/rateLimits/read')console.log(JSON.stringify({{id:m.id,result:{{rateLimits:{{planType:'plus',primary:{{usedPercent:30,windowDurationMins:300}}}}}}}}));"
        ));
        let (windows, plan) = read("node", &args, Duration::from_secs(20)).await.unwrap();
        assert_eq!((windows[0].utilization, plan.as_deref()), (Some(0.3), Some("plus")));
        let (_b, args) = fake(&format!(
            "{hello}if(m.method==='account/rateLimits/read')console.log(JSON.stringify({{id:m.id,error:{{message:'sem login'}}}}));"
        ));
        let error = read("node", &args, Duration::from_secs(20)).await.unwrap_err();
        assert!(error.to_string().contains("sem login"));
        let (_c, args) = fake("");
        let error = read("node", &args, Duration::from_millis(400)).await.unwrap_err();
        assert!(error.to_string().contains("demorou"));
    }
}
