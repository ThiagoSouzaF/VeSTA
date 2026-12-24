//! O domínio inteiro pelo hub, com um servidor falso; e um teste com o binário real, ignorado por padrão.

use std::{path::PathBuf, sync::Arc, time::Duration};

use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::runtime::Handle;
use vesta_contract::{
    ai::{AskAi, Provider},
    chat::{Activity, ChatHead, Message, Role},
    memory::*,
    now,
};
use vesta_hub::Hub;
use vesta_store::Store;

use crate::{Memory, client::Client, fake::Fake, server::Server, sessions::Job, spool};

struct World {
    hub: Hub,
    store: Store,
    memory: Arc<Memory>,
    fake: Arc<Fake>,
    _dir: TempDir,
}

async fn world() -> World {
    idle_world(Duration::from_secs(60)).await
}

async fn idle_world(idle: Duration) -> World {
    let dir = tempfile::tempdir().unwrap();
    let (fake, endpoint) = Fake::serve().await;
    let hub = Hub::new(Handle::current());
    let store = Store::open(&dir.path().join("vesta.db")).unwrap();
    store.save_doc("projects", "p1", &json!({ "id": "p1", "name": "App", "path": "C:/proj" })).unwrap();
    let client = Client::new(Server::at(dir.path().join("memory"), endpoint)).unwrap();
    let memory = crate::start(&hub, &store, client, idle);
    World { hub, store, memory, fake, _dir: dir }
}

impl World {
    /// Drael, para o turno não precisar do binário (Claude e Codex usam o gancho nativo).
    fn chat(&self, id: &str) -> ChatHead {
        let chat = ChatHead {
            id: id.into(),
            title: "Login".into(),
            provider: Provider::Drael,
            project_id: Some("p1".into()),
            ..Default::default()
        };
        self.store.save_chat(&chat).unwrap();
        chat
    }

    async fn settle(&self) {
        let (done, flushed) = tokio::sync::oneshot::channel();
        self.memory.queue(Job::Flush(done)).unwrap();
        flushed.await.unwrap();
    }

    async fn turn(&self, chat: &str, text: &str, answer: &str) {
        for (id, role, text) in [("u", Role::User, text), ("a", Role::Assistant, answer)] {
            let message =
                Message { id: id.into(), role, text: text.into(), created_at: now(), ..Default::default() };
            self.store.save_message(chat, &message).unwrap();
        }
        self.hub.ask(MemoryTurnStarted { chat: chat.into(), text: text.into() }).await.unwrap();
        let tools = [("memory", "Memória consultada"), ("command", "Bash")].map(|(kind, label)| Activity {
            kind: Some(kind.into()),
            label: label.into(),
            ..Default::default()
        });
        let reply = Message { text: answer.into(), activities: tools.into(), ..Default::default() };
        self.hub.ask(MemoryTurnEnded { chat: chat.into(), reply: Arc::new(reply) }).await.unwrap();
        self.settle().await;
    }

    async fn finished_run(&self) -> Run {
        for _ in 0..500 {
            let run = self.hub.ask(GetConsolidation).await.unwrap().runs.remove(0);
            if run.status != RunStatus::Running {
                return run;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("a consolidação não terminou");
    }
}

fn names(events: &[(String, Value)]) -> Vec<&str> {
    events.iter().map(|(url, _)| url.split("event=").nth(1).unwrap().split('&').next().unwrap()).collect()
}

#[tokio::test]
async fn tools_speak_mcp_and_failures_surface() {
    let w = world().await;
    let client = &w.memory.client;
    *w.fake.expire.lock().unwrap() = 1;
    assert_eq!(client.call("memory_status", json!({})).await.unwrap(), "{}");
    assert!(client.call("quebrada", json!({})).await.unwrap_err().to_string().contains("recusada"));
    let seen = w.fake.seen.lock().unwrap();
    assert!(seen.iter().all(|s| s.token == "token-de-teste-123"));
    let initialized = seen.iter().filter(|s| s.body["method"] == "initialize").count();
    assert_eq!(initialized, 2, "a sessão expirada é reaberta uma vez");
    assert!(seen.iter().filter(|s| s.body["method"] == "tools/call").all(|s| s.session == "s-1"));
}

#[tokio::test]
async fn a_chat_is_a_session_until_it_switches_ai_and_then_waits_for_consolidation() {
    let w = world().await;
    let mut chat = w.chat("c1");
    w.turn("c1", "corrija, api_key=sk-abcdefghijklmnopqrstu", "feito").await;
    let events = w.fake.events();
    assert_eq!(names(&events), ["session-start", "user-prompt-submit", "post-tool-use", "stop"]);
    assert!(events[0].0.contains("agent=drael") && events[0].0.contains("project=p1"));
    assert_eq!(events[0].1["cwd"], "C:/proj");
    assert!(!events[1].1["prompt"].as_str().unwrap().contains("sk-abc"));
    assert_eq!(events[2].1["tool_name"], "Bash");
    assert_eq!(events[3].1["last_assistant_message"], "feito");

    chat.provider = Provider::OpenCode;
    w.store.save_chat(&chat).unwrap();
    w.hub
        .ask(MemoryHandoff { chat: "c1".into(), from: HandoffFrom::Provider(Provider::Drael) })
        .await
        .unwrap();
    w.turn("c1", "continue", "ok").await;
    let events = w.fake.events();
    let end = events.iter().find(|(url, _)| url.contains("event=session-end")).unwrap();
    assert_eq!(end.1["session_id"], events[0].1["session_id"]);
    assert_eq!(end.1["reason"], "switch");
    let summary = w.fake.calls("memory_handoff_begin")[0]["summary"].as_str().unwrap().to_owned();
    assert!(summary.contains("passou de drael para opencode") && summary.contains("feito"), "{summary}");
    assert_eq!(w.hub.ask(GetConsolidation).await.unwrap().waiting, 1);

    // Apagado: o trecho aberto é fechado e nada do chat é consolidado.
    w.store.delete_chat("c1").unwrap();
    w.hub.ask(ForgetChatMemory { chat: "c1".into() }).await.unwrap();
    w.settle().await;
    assert!(w.fake.events().last().unwrap().1["reason"] == "deleted");
    assert_eq!(w.hub.ask(GetConsolidation).await.unwrap().waiting, 0);
}

#[tokio::test]
async fn an_idle_chat_is_closed_on_its_own() {
    let w = idle_world(Duration::from_millis(50)).await;
    w.chat("c1");
    w.turn("c1", "a", "b").await;
    for _ in 0..200 {
        if w.hub.ask(GetConsolidation).await.unwrap().waiting == 1 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("o trecho parado não foi fechado");
}

#[tokio::test]
async fn context_brings_profile_once_and_each_note_once() {
    let w = world().await;
    let mut chat = w.chat("c1");
    let ask = |prompt: &str, fresh| MemoryContext { chat: "c1".into(), prompt: prompt.into(), fresh };
    let first = w.hub.ask(ask("oi", true)).await.unwrap();
    assert!(first.text.contains("Respostas curtas") && first.text.contains("Projeto p1"), "{}", first.text);
    let later = w.hub.ask(ask("login expirando", false)).await.unwrap();
    assert!(later.text.contains("Nota A") && !later.text.contains("Respostas curtas"));
    assert_eq!(w.hub.ask(ask("login expirando", false)).await.unwrap(), Recall::default());
    assert!(w.hub.ask(MemoryEndpoint { chat: "c1".into() }).await.unwrap().is_some());

    chat.memory = false;
    w.store.save_chat(&chat).unwrap();
    assert_eq!(w.hub.ask(ask("login", true)).await.unwrap(), Recall::default());
    assert_eq!(w.hub.ask(MemoryEndpoint { chat: "c1".into() }).await.unwrap(), None);
}

#[tokio::test]
async fn a_run_writes_the_pages_and_failures_keep_the_stretch_three_times() {
    let w = world().await;
    w.chat("c1");
    w.hub.serve(|ask: AskAi| async move {
        anyhow::ensure!(!ask.model.eq("falha"), "cota esgotada");
        let page = json!({ "pages": [{ "type": "rule", "title": "TTL em ms", "body": "Use _MS." }] });
        Ok(format!("```json\n{page}\n```"))
    });
    let nothing = w.hub.ask(RunConsolidation).await.unwrap_err();
    assert!(nothing.to_string().contains("Nada para consolidar"));

    w.turn("c1", "o login expira cedo", "era o TTL").await;
    w.memory.queue(Job::Recover).unwrap();
    w.settle().await;
    let set = |model: &str| SetConsolidation { model: Some(model.into()), ..Default::default() };
    w.hub.ask(set("falha")).await.unwrap();
    for left in [1, 1, 0] {
        w.hub.ask(RunConsolidation).await.unwrap();
        let run = w.finished_run().await;
        assert!(run.status == RunStatus::Error && run.error.contains("cota"), "{run:?}");
        assert_eq!(w.hub.ask(GetConsolidation).await.unwrap().waiting, left);
    }

    w.turn("c1", "de novo", "ok").await;
    w.memory.queue(Job::Recover).unwrap();
    w.settle().await;
    w.hub.ask(set("")).await.unwrap();
    w.hub.ask(RunConsolidation).await.unwrap();
    let run = w.finished_run().await;
    assert_eq!((run.status, run.stretches, run.pages), (RunStatus::Ok, 1, 1), "{run:?}");
    assert_eq!(w.fake.calls("memory_write_page")[0]["path"], "_rules/ttl-em-ms.md");
    let notes = w.hub.ask(Notes::default()).await.unwrap();
    assert_eq!((notes[0].kind, notes[0].project_id.as_deref()), (NoteKind::Insight, Some("p1")));
}

fn real_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../runtime/ai-memory.exe")
}

#[tokio::test]
#[ignore = "usa o ai-memory.exe real"]
async fn the_real_server_starts_recovers_its_queue_and_stops() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("memory");
    let client = Client::new(Server::new(real_exe(), data.clone())).unwrap();
    client.endpoint().await.unwrap();
    client.ensure_project(&crate::protocol::scope(Some("p1"))).await.unwrap();
    let first = client.endpoint().await.unwrap();
    let pid = client.server.pid().await.unwrap();
    client.server.stop().await;
    assert!(crate::lock::image_of(pid).await.is_none(), "o processo que iniciamos terminou");

    // Um evento que não achou servidor (porta morta, token velho), como depois de uma queda.
    let mut hook = vesta_proc::command(real_exe())
        .arg("--data-dir")
        .arg(&data)
        .args(["hook", "--event", "user-prompt-submit", "--agent", "claude-code"])
        .args(["--server-url", "http://127.0.0.1:1"])
        .env("AI_MEMORY_AUTH_TOKEN", "old")
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let payload =
        json!({ "session_id": "11111111-1111-4111-8111-111111111111", "cwd": "C:/x", "prompt": "oi" });
    let mut input = hook.stdin.take().unwrap();
    tokio::io::AsyncWriteExt::write_all(&mut input, payload.to_string().as_bytes()).await.unwrap();
    drop(input);
    assert!(hook.wait().await.unwrap().success());
    assert_eq!(spool::count(&data), 1);

    let client = Client::new(Server::new(real_exe(), data.clone())).unwrap();
    let second = client.endpoint().await.unwrap();
    assert_eq!(second, first, "mesma porta e mesmo token entre execuções");
    for _ in 0..300 {
        if spool::count(&data) == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(spool::count(&data), 0);
    let status = client.call("memory_status", crate::protocol::scope(Some("p1"))).await.unwrap();
    assert!(status.contains("counts"), "{status}");
    client
        .stop_with_answer(
            Provider::Claude,
            &json!({ "session_id": "11111111-1111-4111-8111-111111111111",
        "cwd": "C:/x", "hook_event_name": "Stop", "last_assistant_message": "feito" }),
        )
        .await
        .unwrap();
    assert!(!client.profile().await.unwrap().iter().any(Value::is_null));
    client.server.stop().await;
}
