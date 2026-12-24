//! Os drivers contra CLIs falsas escritas em Node. Nenhuma IA de verdade é chamada.

use std::time::Duration;

use vesta_contract::{ai::Provider, chat::TaskStatus};

use super::*;

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

fn launch(script: String, protocol: Protocol) -> Launch {
    Launch { exe: "node".into(), args: vec![script], env: Vec::new(), protocol }
}

fn options() -> Options {
    Options {
        linger: Duration::from_millis(300),
        nudge: Duration::from_millis(200),
        request_timeout: Duration::from_millis(500),
    }
}

fn claude(follow: bool, env: &[(&str, &str)]) -> Session {
    let env = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let turn = Turn { prompt: "oi".into(), follow, env, ..Default::default() };
    run(turn, launch(fixture("fake-claude.cjs"), Protocol::Claude), options()).unwrap()
}

async fn next(session: &mut Session) -> Signal {
    let signal = tokio::time::timeout(Duration::from_secs(30), session.signals.recv()).await;
    signal.expect("o turno não andou").expect("o canal fechou antes da hora")
}

/// Os sinais até o que interessa, inclusive.
async fn until(session: &mut Session, wanted: impl Fn(&Signal) -> bool) -> Vec<Signal> {
    let mut seen = Vec::new();
    loop {
        let signal = next(session).await;
        let done = wanted(&signal);
        seen.push(signal);
        if done {
            return seen;
        }
    }
}

fn ended(signal: &Signal) -> bool {
    matches!(signal, Signal::TurnEnded { .. })
}

fn exited(signal: &Signal) -> bool {
    matches!(signal, Signal::Exited)
}

fn outcome(signals: &[Signal]) -> (&str, Option<&str>, bool) {
    let found = signals.iter().rev().find_map(|s| match s {
        Signal::TurnEnded { text, error, following } => Some((text.as_str(), error.as_deref(), *following)),
        _ => None,
    });
    found.expect("sem fim de turno")
}

#[tokio::test]
async fn claude_follows_the_background_task_and_returns_by_itself() {
    let mut s = claude(true, &[("FAKE_DELAY", "600")]);
    let first = until(&mut s, ended).await;
    assert_eq!(outcome(&first), ("iniciado", None, true));
    assert!(first.iter().any(|x| matches!(x, Signal::Session(id) if id == "sess-1")));
    assert!(first.iter().any(|x| matches!(x, Signal::Tasks(t) if t.len() == 1 && t[0].task_id == "t1")));
    let rest = until(&mut s, exited).await;
    assert!(rest.iter().any(|x| matches!(x, Signal::TurnStarted)));
    assert!(rest.iter().any(|x| matches!(x, Signal::Activity(a) if a.status == TaskStatus::Done)));
    assert_eq!(outcome(&rest), ("PRONTO-123 retorno do processo", None, false));
    assert!(s.signals.recv().await.is_none(), "nada chega depois de Exited");
}

#[tokio::test]
async fn claude_takes_a_message_while_following_and_can_stop_following() {
    let mut s = claude(true, &[("FAKE_DELAY", "60000")]);
    until(&mut s, ended).await;
    s.control.say("mais uma pergunta");
    let answer = until(&mut s, ended).await;
    let (text, error, following) = outcome(&answer);
    assert!(text.starts_with("resposta 2") && error.is_none() && following);
    assert!(!answer.iter().any(|x| matches!(x, Signal::TurnStarted)));
    s.control.stop_following();
    let rest = until(&mut s, exited).await;
    assert!(!rest.iter().any(ended), "sem turno em andamento não há fim de turno");
}

#[tokio::test]
async fn claude_is_nudged_when_it_does_not_return_and_stop_task_reaches_it() {
    let mut s = claude(true, &[("FAKE_MODE", "quiet"), ("FAKE_DELAY", "60000")]);
    until(&mut s, ended).await;
    s.control.stop_task("t1");
    let rest = until(&mut s, exited).await;
    assert!(rest.iter().any(|x| matches!(x, Signal::Activity(a) if a.status == TaskStatus::Stopped)));
    assert!(rest.iter().any(|x| matches!(x, Signal::TurnStarted)));
    assert!(outcome(&rest).0.contains("O processo em"), "o empurrão chegou à CLI");
}

#[tokio::test]
async fn claude_without_follow_ends_and_stop_is_not_an_error() {
    let mut s = claude(false, &[("FAKE_DELAY", "60000")]);
    let all = until(&mut s, exited).await;
    assert_eq!(outcome(&all), ("iniciado", None, false));

    let script = "process.stdin.resume(); setInterval(() => {}, 1000);";
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mudo.js");
    std::fs::write(&file, script).unwrap();
    let launch = launch(file.to_string_lossy().into_owned(), Protocol::Claude);
    let mut s = run(Turn::default(), launch, options()).unwrap();
    s.control.stop();
    let all = until(&mut s, exited).await;
    assert_eq!(outcome(&all), ("", None, false));
}

#[tokio::test]
async fn claude_permission_goes_to_the_person_and_a_crash_is_an_error_without_the_token() {
    let script = r#"
const out = (o) => console.log(JSON.stringify(o));
require('readline').createInterface({ input: process.stdin }).on('line', (l) => {
  const m = JSON.parse(l);
  if (m.type === 'user') out({ type: 'control_request', request_id: 'r1',
    request: { subtype: 'can_use_tool', tool_name: 'Bash', input: { command: 'ls' } } });
  if (m.type === 'control_response') {
    process.stderr.write(m.response.response.behavior + ' ' + process.env.T);
    process.exit(2);
  }
});
"#;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pede.js");
    std::fs::write(&file, script).unwrap();
    let token = "segredo-de-teste".to_string();
    let server = crate::McpServer {
        name: "x".into(),
        url: String::new(),
        token: token.clone(),
        token_env: "T".into(),
    };
    let turn = Turn { servers: vec![server], env: vec![("T".into(), token)], ..Default::default() };
    let mut s = run(turn, launch(file.to_string_lossy().into_owned(), Protocol::Claude), options()).unwrap();
    let Some(Signal::Ask(ask, reply)) = until(&mut s, |x| matches!(x, Signal::Ask(..))).await.pop() else {
        panic!()
    };
    assert_eq!((ask.tool.as_str(), ask.command.as_str()), ("Bash", "ls"));
    reply.send(Answer { allow: true, message: String::new() }).unwrap();
    let all = until(&mut s, exited).await;
    assert_eq!(outcome(&all).1, Some("allow [removido]"));
}

async fn codex(mode: &str) -> String {
    let turn = Turn {
        provider: Provider::Codex,
        env: vec![("FAKE_CODEX".into(), mode.into())],
        ..Default::default()
    };
    let launch = launch(fixture("fake-codex.cjs"), Protocol::Codex { thread: serde_json::json!({}) });
    // Só o mudo espera o prazo vencer; os outros precisam de tempo para o node abrir.
    let options = if mode == "silent" { options() } else { Options::default() };
    let mut s = run(turn, launch, options).unwrap();
    let all = until(&mut s, exited).await;
    outcome(&all).1.expect("o turno tinha de falhar").to_string()
}

#[tokio::test]
async fn codex_that_is_mute_or_dies_ends_the_turn_with_an_error() {
    assert!(codex("silent").await.contains("não respondeu a initialize"));
    assert!(codex("exit").await.contains("código 3"));
}

#[tokio::test]
async fn opencode_that_closes_the_stream_early_is_an_error() {
    let turn = Turn { provider: Provider::OpenCode, ..Default::default() };
    let protocol = Protocol::OpenCode { model: None, agent: "build".into() };
    let mut s = run(turn, launch(fixture("fake-opencode.cjs"), protocol), options()).unwrap();
    let all = until(&mut s, exited).await;
    assert!(outcome(&all).1.unwrap().contains("encerrou a conexão antes de terminar"));
    assert!(all.iter().any(|x| matches!(x, Signal::Session(id) if id == "ses_fake")));
}
