//! O servidor de verdade, por HTTP, contra serviços de mentira no hub.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use serde_json::{Value, json};
use tokio::runtime::Handle;
use vesta_contract::{
    backup::{BackupState, GetBackupState},
    chat::*,
    quests::*,
    refine::{ProposeRefine, Proposed},
    settings::{GetSettings, SaveSettings, Settings, Theme},
    skills::{SkillBrief, SkillsFor},
    teams::{TeamBoard, TeamNewTask},
    tools::*,
};
use vesta_hub::Hub;

struct World {
    hub: Hub,
    settings: Arc<Mutex<Settings>>,
    logged: Arc<Mutex<Vec<String>>>,
    http: reqwest::Client,
}

/// Chats de mentira: o id diz o que ele é.
fn chat(id: &str) -> ChatHead {
    let extra = match id {
        "lead" => json!({ "questId": "q1", "questRole": "lead" }),
        "step" => json!({ "questId": "q1", "stepId": "s1" }),
        "agente" => json!({ "teamId": "t1", "memberId": "dev", "skills": false }),
        "refino" => json!({ "refine": { "kind": "skill", "name": "x" } }),
        _ => json!({}),
    };
    let mode = if id == "consulta" { vesta_contract::ai::Mode::Read } else { Default::default() };
    ChatHead { id: id.into(), mode, extra: serde_json::from_value(extra).unwrap(), ..Default::default() }
}

fn world() -> World {
    let hub = Hub::new(Handle::current());
    let settings = Arc::new(Mutex::new(Settings::default()));
    let logged = Arc::new(Mutex::new(Vec::new()));
    hub.serve(|r: GetChat| async move { Ok(chat(&r.0)) });
    let s = settings.clone();
    hub.serve(move |_: GetSettings| {
        let current = s.lock().unwrap().clone();
        async move { Ok(current) }
    });
    let s = settings.clone();
    hub.serve(move |SaveSettings(new)| {
        *s.lock().unwrap() = new.clone();
        async move { Ok(new) }
    });
    hub.serve(|_: GetBackupState| async { Ok(BackupState::default()) });
    hub.serve(|_: SkillsFor| async { Ok(SkillBrief::default()) });
    hub.serve(|_: Notify| async { Ok(()) });
    hub.serve(|GetQuest(id)| async move {
        let step = Step { id: "s1".into(), title: "Fazer".into(), ..Default::default() };
        Ok(Quest { id, steps: vec![step], ..Default::default() })
    });
    let l = logged.clone();
    hub.serve(move |r: LogQuest| {
        l.lock().unwrap().push(r.text);
        async { Ok(()) }
    });
    hub.serve(|r: PauseQuest| async move {
        Ok(Quest { id: r.0, status: QuestStatus::Paused, ..Default::default() })
    });
    hub.serve(|r: TeamBoard| async move { Ok(json!({ "chat": r.chat })) });
    hub.serve(|r: TeamNewTask| async move { Ok(json!([r.chat, r.to, r.title, r.detail])) });
    hub.serve(|r: ProposeRefine| async move {
        Ok(Proposed { guardada: true, proximo: format!("{} {}", r.chat, r.args), ..Default::default() })
    });
    vesta_tools::mount(&hub);
    World { hub, settings, logged, http: reqwest::Client::new() }
}

impl World {
    async fn servers(&self, chat: &str) -> BTreeMap<String, ToolServer> {
        let toolbox = self.hub.ask(ToolsFor { chat: chat.into() }).await.unwrap();
        toolbox.servers.into_iter().map(|s| (s.name.clone(), s)).collect()
    }

    async fn post(&self, server: &ToolServer, message: Value) -> reqwest::Response {
        let request = self.http.post(&server.url).bearer_auth(&server.token);
        request.body(message.to_string()).send().await.unwrap()
    }

    async fn rpc(&self, server: &ToolServer, method: &str, params: Value) -> Value {
        let message = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let text = self.post(server, message).await.text().await.unwrap();
        serde_json::from_str::<Value>(&text).unwrap()["result"].take()
    }

    async fn names(&self, server: &ToolServer) -> Vec<String> {
        let list = self.rpc(server, "tools/list", json!({})).await;
        list["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().into()).collect()
    }

    async fn call(&self, server: &ToolServer, name: &str, arguments: Value) -> (bool, String) {
        let out = self.rpc(server, "tools/call", json!({ "name": name, "arguments": arguments })).await;
        (out["isError"] == true, out["content"][0]["text"].as_str().unwrap().into())
    }
}

#[tokio::test]
async fn each_chat_gets_only_its_servers_with_its_own_tokens() {
    let w = world();
    let lead = w.servers("lead").await;
    assert_eq!(lead.keys().collect::<Vec<_>>(), ["vesta-app", "vesta-quest"]);
    assert_eq!(lead["vesta-quest"].token_env, "VESTA_QUEST_TOKEN");
    assert!(w.servers("step").await.is_empty());
    let common = w.servers("comum").await;
    assert_ne!(common["vesta-app"].token, lead["vesta-app"].token);
    assert_eq!(w.servers("comum").await["vesta-app"].token, common["vesta-app"].token);
    let toolbox = w.hub.ask(ToolsFor { chat: "comum".into() }).await.unwrap();
    assert!(toolbox.hints[0].contains("vesta-app"));
}

#[tokio::test]
async fn the_protocol_works_and_outsiders_are_turned_away() {
    let w = world();
    let servers = w.servers("lead").await;
    let app = &servers["vesta-app"];
    assert!(app.url.starts_with("http://127.0.0.1:"));
    let hello = w.rpc(app, "initialize", json!({ "protocolVersion": "2025-03-26" })).await;
    assert_eq!(
        (&hello["protocolVersion"], &hello["serverInfo"]["name"]),
        (&json!("2025-03-26"), &json!("vesta-app"))
    );
    let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    assert_eq!(w.post(app, note.clone()).await.status(), 202);
    assert_eq!(w.rpc(app, "ping", json!({})).await, json!({}));

    let with = |token: &str| ToolServer { token: token.into(), ..app.clone() };
    assert_eq!(w.post(&with("errado"), note.clone()).await.status(), 401);
    // O token de um servidor não abre outro.
    assert_eq!(w.post(&with(&servers["vesta-quest"].token), note.clone()).await.status(), 401);
    for (header, value) in [("host", "evil.example:80"), ("origin", "https://evil.example")] {
        let request = w.http.post(&app.url).bearer_auth(&app.token).header(header, value);
        assert_eq!(request.body(note.to_string()).send().await.unwrap().status(), 403, "{header}");
    }
    let big =
        json!({ "jsonrpc": "2.0", "id": 1, "method": "ping", "params": { "x": "a".repeat(1_100_000) } });
    let refused = w.http.post(&app.url).bearer_auth(&app.token).body(big.to_string()).send().await;
    assert!(refused.map_or(true, |r| r.status() == 413));

    w.hub.stop().await;
    tokio::task::yield_now().await;
    let after = w.http.post(&app.url).bearer_auth(&app.token).body(note.to_string()).send().await;
    assert!(after.is_err(), "o servidor para junto com o app");
}

#[tokio::test]
async fn a_read_only_chat_sees_preferences_but_cannot_change_them() {
    let w = world();
    let read = &w.servers("consulta").await["vesta-app"];
    let names = w.names(read).await;
    assert!(names.contains(&"vesta_settings_get".into()) && !names.contains(&"vesta_settings_update".into()));
    let (error, text) = w.call(read, "vesta_settings_update", json!({ "theme": "paper" })).await;
    assert!(error && text.contains("indisponível"));
    assert_eq!(w.settings.lock().unwrap().theme, Theme::Ink);

    let edit = &w.servers("comum").await["vesta-app"];
    let (error, text) = w.call(edit, "vesta_settings_update", json!({ "theme": "neon" })).await;
    assert!(error && text.contains("valor não aceito"));
    let change = json!({ "theme": "paper", "capture": false, "desconhecido": 1 });
    let (error, text) = w.call(edit, "vesta_settings_update", change).await;
    assert!(!error, "{text}");
    let saved = w.settings.lock().unwrap().clone();
    assert_eq!((saved.theme, &saved.extra["capture"]), (Theme::Paper, &json!(false)));
    assert!(!saved.extra.contains_key("desconhecido"));
}

#[tokio::test]
async fn the_quest_chat_acts_only_on_its_own_quest() {
    let w = world();
    let quest = &w.servers("lead").await["vesta-quest"];
    assert!(w.names(quest).await.contains(&"chat_read".into()));
    // O id da quest vem do token: o que a IA mandar é descartado.
    let (error, text) = w.call(quest, "quest_pause", json!({ "id": "outra" })).await;
    assert!(!error && text.contains("paused"), "{text}");
    assert_eq!(w.logged.lock().unwrap().as_slice(), ["Chat da quest: pausou a quest."]);
    let (error, text) = w.call(quest, "chat_read", json!({ "chatId": "comum" })).await;
    assert!(error && text.contains("não pertence"), "{text}");
}

#[tokio::test]
async fn a_team_agent_speaks_as_its_own_chat_even_when_only_reading() {
    let w = world();
    let servers = w.servers("agente").await;
    assert_eq!(servers.keys().collect::<Vec<_>>(), ["vesta-team"]);
    let team = &servers["vesta-team"];
    let list = w.rpc(team, "tools/list", json!({})).await;
    let tools = list["tools"].as_array().unwrap();
    assert!(tools.len() == 4 && tools.iter().all(|t| t["annotations"]["readOnlyHint"] == true));
    let task = json!({ "para": "Dev", "titulo": "Formulário", "chat": "outro" });
    let (error, text) = w.call(team, "vesta_team_task", task).await;
    assert!(!error && text == r#"["agente","Dev","Formulário",""]"#, "{text}");
}

#[tokio::test]
async fn a_refine_chat_can_propose_even_only_reading_and_with_no_skill_on() {
    let w = world();
    let skills = &w.servers("refino").await["vesta-skills"];
    let names = w.names(skills).await;
    assert!(names.contains(&"vesta_refine_context".into()));
    let args = json!({ "mudancas": ["a"], "chat": "outro" });
    let (error, text) = w.call(skills, "vesta_refine_propose", args).await;
    assert!(!error && text.contains("refino {") && !text.contains("outro"), "{text}");
    assert!(!w.servers("comum").await.contains_key("vesta-skills"));
}
