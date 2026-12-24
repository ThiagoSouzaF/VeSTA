use std::path::Path;

use serde_json::Value;
use vesta_contract::ai::{Effort, Mode, Provider};

use super::*;
use crate::session::McpServer;

fn turn(provider: Provider, mode: Mode) -> Turn {
    Turn { provider, mode, ..Default::default() }
}

fn launch(turn: &Turn) -> Launch {
    command(turn, Path::new("ia.exe")).unwrap()
}

fn server(name: &str) -> McpServer {
    let token_env = "VESTA_TOKEN".into();
    McpServer {
        name: name.into(),
        url: "http://127.0.0.1:1/mcp".into(),
        token: "segredo-de-teste".into(),
        token_env,
    }
}

fn thread(turn: &Turn) -> Value {
    let Protocol::Codex { thread } = launch(turn).protocol else { panic!() };
    thread
}

#[test]
fn claude_is_launched_so_that_each_mode_asks_what_it_must() {
    let args = |mode| launch(&turn(Provider::Claude, mode)).args.join(" ");
    let ask = args(Mode::Ask);
    assert!(ask.contains("--permission-mode default --permission-prompt-tool stdio"));
    assert!(ask.contains("--input-format stream-json"));
    assert!(args(Mode::Edit).contains("bypassPermissions --permission-prompt-tool stdio"));
    assert!(args(Mode::Read).contains("--permission-mode plan --permission-prompts none"));
    let quest = Turn { servers: vec![server("vesta-quest")], ..turn(Provider::Claude, Mode::Read) };
    let quest = launch(&quest).args.join(" ");
    assert!(quest.contains("--disallowedTools Edit Write") && !quest.contains("plan"));
}

#[test]
fn session_model_effort_and_folders_reach_the_command_line() {
    let dir = tempfile::tempdir().unwrap();
    let mut turn = turn(Provider::Claude, Mode::Edit);
    assert!(!launch(&turn).args.contains(&"--effort".into()));
    turn.effort = Some(Effort::Max);
    turn.session = Some("abc".into());
    turn.model = "m".into();
    turn.read_dirs = vec![dir.path().into(), dir.path().join("nao-existe")];
    let line = launch(&turn).args.join(" ");
    assert!(line.contains("--model m --effort max --resume abc"));
    assert_eq!(line.matches("--add-dir").count(), 1);

    turn.provider = Provider::Codex;
    assert!(launch(&turn).args.contains(&"model_reasoning_effort=\"xhigh\"".into()));

    turn.provider = Provider::OpenCode;
    let env = launch(&turn).env;
    let permission: Value = serde_json::from_str(&env[0].1).unwrap();
    assert_eq!(permission["external_directory"]["*"], "ask");
}

#[test]
fn codex_and_opencode_follow_the_mode() {
    let read = thread(&turn(Provider::Codex, Mode::Read));
    assert_eq!(
        (read["approvalPolicy"].as_str(), read["sandbox"].as_str()),
        (Some("never"), Some("read-only"))
    );
    let ask = thread(&turn(Provider::Codex, Mode::Ask));
    assert_eq!(
        (ask["approvalPolicy"].as_str(), ask["sandbox"].as_str()),
        (Some("on-request"), Some("read-only"))
    );
    let args = launch(&turn(Provider::Codex, Mode::Read)).args;
    assert_eq!(args[..3], ["app-server", "-c", "analytics.enabled=false"]);

    let oc = launch(&Turn { model: "drael/drael-v1".into(), ..turn(Provider::OpenCode, Mode::Ask) });
    assert_eq!(oc.args[0], "serve");
    let permission: Value = serde_json::from_str(&oc.env[0].1).unwrap();
    assert_eq!(permission["bash"], "ask");
    let Protocol::OpenCode { model, agent } = oc.protocol else { panic!() };
    assert_eq!(model.unwrap()["modelID"], "drael-v1");
    assert_eq!(agent, "build");
}

#[test]
fn mcp_tokens_travel_by_environment_never_on_the_command_line() {
    for provider in [Provider::Claude, Provider::Codex, Provider::OpenCode] {
        let launch = launch(&Turn { servers: vec![server("vesta-memory")], ..turn(provider, Mode::Edit) });
        assert!(!launch.args.join(" ").contains("segredo-de-teste"));
        assert!(launch.env.iter().any(|(k, v)| k == "VESTA_TOKEN" && v == "segredo-de-teste"));
        assert!(launch.env.iter().all(|(k, v)| k == "VESTA_TOKEN" || !v.contains("segredo-de-teste")));
    }
}

#[test]
fn drael_cannot_silently_turn_approval_mode_into_full_access() {
    let args = |turn: &Turn, key| drael::args(turn, r"C:\x\node\node.exe", key);
    let error = args(&turn(Provider::Drael, Mode::Ask), Some("k")).unwrap_err();
    assert!(error.to_string().contains("aprovações"));
    let other = Turn { model: "outro".into(), ..turn(Provider::Drael, Mode::Read) };
    assert!(args(&other, Some("k")).unwrap_err().to_string().contains("drael-v1"));
    assert!(args(&turn(Provider::Drael, Mode::Read), None).is_err());
    let read = Turn { servers: vec![server("vesta-memory")], ..turn(Provider::Drael, Mode::Read) };
    let line = args(&read, Some("k")).unwrap().join(" ");
    assert!(
        line.contains(r"C:\x\drael.js -p")
            && line.contains("--mode plan")
            && !line.contains("vesta-memory__")
    );
}
