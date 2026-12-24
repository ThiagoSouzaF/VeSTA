use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
};

use chrono::{Local, TimeZone};
use futures::FutureExt;
use serde_json::{Map, Value, json};
use vesta_ai::{Control, Session, Signal, Turn};
use vesta_contract::{
    agents::{Agent, CheckResult, RunStatus, Schedule, ScheduleKind, SkillText, Verdict},
    ai::{Mode, Provider},
    usage::Tokens,
};

use crate::{scheduler::Task, scheduler::task_xml, *};

/// O que a IA de mentira recebeu.
type Seen = Arc<Mutex<Vec<Turn>>>;
/// Os comandos do agendador de mentira e o XML que ele recebeu.
type Scheduled = Arc<Mutex<Vec<(Vec<String>, String)>>>;

fn fake(home: &Path, replies: &[&str]) -> (Runner, Seen, Scheduled) {
    let (seen, scheduled) = (Seen::default(), Scheduled::default());
    let replies = Mutex::new(replies.iter().map(|r| r.to_string()).collect::<Vec<_>>());
    let mut runner = Runner::new(home.join("agents-home"));
    runner.temp = home.to_owned();
    let turns = seen.clone();
    runner.ai = Arc::new(move |turn| {
        turns.lock().unwrap().push(turn);
        let text = replies.lock().unwrap().remove(0);
        let (sender, signals) = tokio::sync::mpsc::unbounded_channel();
        let tokens = Tokens { input_tokens: 10, output_tokens: 2, cache_tokens: 1, cost_usd: 0.0 };
        sender.send(Signal::Cost(tokens))?;
        sender.send(Signal::TurnEnded { text, error: None, following: false })?;
        sender.send(Signal::Exited)?;
        Ok(Session { signals, control: Control::new().0 })
    });
    let calls = scheduled.clone();
    runner.schtasks = Arc::new(move |args| {
        let xml = args.iter().position(|a| a == "/xml").map_or_else(String::new, |i| {
            let bytes = fs::read(&args[i + 1]).unwrap();
            let units: Vec<u16> = bytes.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            String::from_utf16(&units).unwrap()
        });
        calls.lock().unwrap().push((args, xml));
        async { Ok(()) }.boxed()
    });
    let exe = home.join("claude.exe");
    fs::write(&exe, "").unwrap();
    let config = json!({ "ais": { "claude": { "exe": exe } }, "scheduler": "windows",
        "launcher": { "exe": "C:\\Program Files\\VeSTA\\vesta.exe", "args": ["--vesta-agent"] } });
    runner.set_config(serde_json::from_value::<Map<String, Value>>(config).unwrap()).unwrap();
    (runner, seen, scheduled)
}

fn agent() -> Agent {
    Agent {
        id: "a1".into(),
        name: "Revisão diária".into(),
        prompt: "Revise o projeto".into(),
        mode: Mode::Ask,
        criteria: vec!["há um relatório".into()],
        schedule: Schedule { kind: ScheduleKind::Weekly, time: "07:05".into(), days: vec![1, 3], hours: 4 },
        ..Default::default()
    }
}

#[test]
fn the_package_has_the_same_fingerprint_as_the_old_app() {
    let package: Package = serde_json::from_value(json!({
        "format": 1, "vestaId": "a1", "name": "Bom dia", "prompt": "Diga \"oi\"\ncom acentuação",
        "provider": "claude", "model": "", "mode": "read",
        "schedule": { "kind": "weekly", "time": "08:30", "days": [1, 3], "hours": 4 }, "catchUp": true,
        "lessons": ["x"], "criteria": [], "check": true, "skills": [{ "name": "s", "body": "corpo\t1" }],
        "cwd": null, "projectName": "",
    }))
    .unwrap();
    // Calculado com o Node sobre o mesmo objeto.
    assert_eq!(package_hash(&package), "7533d845ebdc");
    let without = Package { skills: Vec::new(), ..package.clone() };
    assert_ne!(package_hash(&without), package_hash(&package));
    let made = Package::new(&agent(), None, String::new(), Vec::new());
    assert_eq!(made.mode, Mode::Read, "ninguém aprova um passo com o app fechado");
}

#[test]
fn the_task_xml_is_the_one_the_old_app_registered() {
    let now = Local.with_ymd_and_hms(2026, 12, 23, 10, 20, 0).unwrap();
    let schedule = agent().schedule;
    let args = ["run".to_owned(), "um agent".into()];
    let task = Task { name: "A & B", schedule: &schedule, catch_up: true, command: "v.exe", args: &args };
    let xml = task_xml(&task, now).unwrap();
    assert!(xml.contains("<StartBoundary>2026-12-23T07:05:00</StartBoundary>"));
    assert!(xml.contains("<DaysOfWeek><Monday /><Wednesday /></DaysOfWeek>"));
    assert!(xml.contains("<Description>Agent do VeSTA: A &amp; B</Description>"));
    assert!(xml.contains("<Arguments>run &quot;um agent&quot;</Arguments>"));
    assert!(xml.contains("<StartWhenAvailable>true</StartWhenAvailable>"));
    let every = Schedule { kind: ScheduleKind::Interval, ..schedule.clone() };
    let xml = task_xml(&Task { schedule: &every, ..task }, now).unwrap();
    assert!(xml.contains("2026-12-23T14:20:00") && xml.contains("<Interval>PT4H</Interval>"));
    let manual = Schedule { kind: ScheduleKind::Manual, ..schedule.clone() };
    assert!(task_xml(&Task { schedule: &manual, ..task }, now).is_none());
}

#[tokio::test]
async fn installing_writes_the_folder_and_registers_and_removing_undoes_it() {
    let temp = tempfile::tempdir().unwrap();
    let (runner, _, scheduled) = fake(temp.path(), &[]);
    let skills = vec![SkillText { name: "rev".into(), body: "corpo".into() }];
    let package = Package::new(&agent(), None, "Site".into(), skills);
    let first = runner.install(package.clone()).await.unwrap();
    assert_eq!((first.slug.as_str(), first.updated), ("revisao-diaria", false));
    assert_eq!(first.task, r"\VeSTA\vesta-agent-revisao-diaria");
    assert!(runner.install(package.clone()).await.unwrap().updated);
    let dir = runner.home.join("agents/revisao-diaria");
    assert_eq!(fs::read_to_string(dir.join("skills/rev.md")).unwrap(), "corpo");
    let json: Value = serde_json::from_str(&fs::read_to_string(dir.join("agent.json")).unwrap()).unwrap();
    assert_eq!(
        (&json["vestaId"], &json["skillNames"][0], &json["hash"]),
        (&json!("a1"), &json!("rev"), &json!(package.hash))
    );
    assert!(json.get("skills").is_none() && json["cwd"].is_null());
    let (args, xml) = scheduled.lock().unwrap()[0].clone();
    assert_eq!(args[..3], ["/create", "/tn", &first.task]);
    assert!(xml.contains("<Command>C:\\Program Files\\VeSTA\\vesta.exe</Command>"));
    assert!(xml.contains("--vesta-agent run revisao-diaria --home "));

    assert_eq!(runner.list()[0].vesta_id, "a1");
    runner.remove("revisao-diaria").await.unwrap();
    assert!(!dir.exists() && runner.list().is_empty());
    assert_eq!(scheduled.lock().unwrap().last().unwrap().0[0], "/delete");
    assert!(runner.remove("../fora").await.is_err());
}

#[tokio::test]
async fn a_run_corrects_itself_is_checked_in_a_copy_and_is_recorded() {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("projeto");
    fs::create_dir_all(&project).unwrap();
    let replies = [
        "Lição: rode o build\nVeredito: parcial",
        "Resumo: feito\nVeredito: ok",
        "Conferência: falhou: não há relatório",
        "Resumo: relatório criado\nVeredito: ok",
        "Conferência: ok",
    ];
    let (runner, seen, _) = fake(temp.path(), &replies);
    let cwd = Some(project.to_string_lossy().into_owned());
    runner.install(Package::new(&agent(), cwd, "Site".into(), Vec::new())).await.unwrap();
    let out = runner.run("revisao-diaria", "manual").await.unwrap();
    assert_eq!(out["run"]["status"], "ok");

    let record = runner.runs("revisao-diaria", 1).unwrap().remove(0);
    assert_eq!((record.status, record.verdict), (RunStatus::Ok, Some(Verdict::Ok)));
    assert_eq!((record.attempts, record.check), (3, Some(CheckResult::Ok)));
    assert_eq!(record.lessons, ["rode o build"]);
    assert_eq!(record.usage, Some(Usage { input: 50, cached: 5, output: 10 }));
    let seen = seen.lock().unwrap();
    assert!(seen[0].prompt.text.contains("agendador deste computador"));
    assert!(seen[1].prompt.text.contains("## Sua resposta na tentativa anterior"));
    // A conferência roda em cópia, com acesso total e o modelo mais leve.
    assert_ne!(seen[2].cwd, project);
    assert_eq!((seen[2].mode, seen[2].model.as_str()), (Mode::Edit, "claude-sonnet-5-5"));
    assert!(!seen[2].cwd.exists(), "a cópia é apagada");
    assert!(!runner.home.join("agents/revisao-diaria/running.json").exists());
}

#[tokio::test]
async fn only_one_run_at_a_time_and_a_missing_ai_is_an_error_run() {
    let temp = tempfile::tempdir().unwrap();
    let (runner, _, _) = fake(temp.path(), &[]);
    let other = Agent { provider: Provider::Codex, ..agent() };
    runner.install(Package::new(&other, None, String::new(), Vec::new())).await.unwrap();
    let dir = runner.home.join("agents/revisao-diaria");
    let held = crate::folder::lock(&dir).unwrap();
    assert_eq!(runner.run("revisao-diaria", "schedule").await.unwrap()["skipped"], "já está rodando");
    assert!(runner.remove("revisao-diaria").await.is_err());
    drop(held);
    let out = runner.run("revisao-diaria", "schedule").await.unwrap();
    assert!(out["run"]["error"].as_str().unwrap().contains("Codex não está instalado"));
}

#[test]
fn the_command_line_answers_with_the_exit_codes_of_the_node_runner() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().to_string_lossy().into_owned();
    let code = |args: &[&str]| {
        main(args.iter().map(|a| a.to_string()).chain(["--home".into(), home.clone()]).collect())
    };
    assert_eq!(code(&["status"]), 0);
    assert_eq!(code(&["runs", "nao-existe"]), 1);
    assert_eq!(code(&["outra-coisa"]), 2);
}
