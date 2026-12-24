//! O que o celular recebe: o retrato inicial e as novidades, sem nada que seja só do computador.

use std::sync::Arc;

use serde_json::{Value, json};
use vesta_contract::{Event, ai::Mode, chat::*};

use super::support::*;
use crate::Timings;

fn message(id: &str, role: Role, text: &str) -> Message {
    Message { id: id.into(), role, text: text.into(), ..Default::default() }
}

#[tokio::test]
async fn the_snapshot_carries_only_what_the_phone_may_see() {
    let (desk, token) = Desk::paired(Timings::default()).await;
    {
        let mut world = desk.world.lock().unwrap();
        let mut chat = head("c1", Mode::Ask);
        chat.session_id = Some("SESSAO-SECRETA".into());
        chat.extra.insert("workdir".into(), json!(r"C:\segredo\copia"));
        let mut hidden = head("q1", Mode::Edit);
        hidden.extra.insert("agentId".into(), json!("a"));
        world.chats = vec![chat, hidden];
        let mut asked = message("m1", Role::User, "veja");
        let file = json!({ "id": "0123456789ab", "name": "a.png", "path": r"C:\segredo\a.png" });
        asked.extra.insert("attachments".into(), json!([file]));
        asked.extra.insert("nota".into(), json!("segredo"));
        world.messages = vec![("c1".into(), asked), ("q1".into(), message("m2", Role::User, "oculto"))];
    }
    let answer = desk.call(&token, "bootstrap", json!({})).send().await;
    assert_eq!(answer.status, 200);
    let body = String::from_utf8_lossy(&answer.body).to_string();
    for secret in ["segredo", "SESSAO-SECRETA", "oculto", "tokenHash", "claude.exe"] {
        assert!(!body.contains(secret), "vazou {secret}");
    }
    let result = &answer.json()["result"];
    assert_eq!(result["state"]["chats"].as_array().unwrap().len(), 1);
    assert_eq!(result["state"]["chats"][0]["messages"][0]["attachments"][0]["name"], "a.png");
    assert_eq!(result["state"]["projects"], json!([{ "id": "p1", "name": "Loja" }]));
    assert_eq!(result["integrations"]["claude"]["installed"], true);

    // Um chat que o celular não vê também não aceita pedidos.
    let send = |chat: &str| desk.call(&token, "send", json!({ "chatId": chat, "text": "oi" }));
    assert_eq!(send("q1").send().await.status, 404);
    assert_eq!(send("c1").send().await.status, 200);
    assert_eq!(desk.calls(), ["send c1 oi"]);
}

#[tokio::test]
async fn images_come_only_from_the_folder_of_a_visible_chat() {
    let (desk, token) = Desk::paired(Timings::default()).await;
    desk.world.lock().unwrap().chats = vec![head("c1", Mode::Ask)];
    std::fs::write(desk.files.join("0123456789ab-a.gif"), b"GIF89a-dados").unwrap();
    std::fs::write(desk.files.join("ba9876543210-nota.txt"), b"texto").unwrap();
    let get = |id: &str| desk.call(&token, "attachmentData", json!({ "chatId": "c1", "id": id }));
    let image = get("0123456789ab").send().await;
    assert_eq!(image.json()["result"]["mime"], "image/gif");
    assert_eq!(get("ba9876543210").send().await.status, 422);
    assert_eq!(get("..").send().await.status, 400);
}

#[tokio::test]
async fn news_arrive_in_the_shape_the_phone_reads() {
    let (desk, token) = Desk::paired(Timings::default()).await;
    desk.world.lock().unwrap().chats = vec![head("c1", Mode::Ask)];
    let mut socket = desk.live(&token).await;
    let chat = || "c1".to_owned();

    let answer = Message { status: TurnStatus::Running, ..message("a1", Role::Assistant, "") };
    desk.world.lock().unwrap().messages.push((chat(), answer.clone()));
    desk.hub.emit(Event::Message { chat: chat(), message: Arc::new(answer) });
    let state = socket.events_until("state").await.pop().unwrap();
    assert_eq!(state["chatIds"], json!(["c1"]));
    assert_eq!(state["partial"], true);
    assert_eq!(state["chats"][0]["messages"][0]["id"], "a1");

    for text in ["Olá, ", "mundo"] {
        desk.hub.emit(Event::Text { chat: chat(), message: "a1".into(), text: text.into() });
    }
    let activity = Activity { id: Some("t1".into()), label: "Comando".into(), ..Default::default() };
    desk.hub.emit(Event::Activity { chat: chat(), message: "a1".into(), activity });
    let permission = Permission {
        id: "perm".into(),
        chat_id: chat(),
        status: PermissionStatus::Pending,
        ..Default::default()
    };
    desk.hub.emit(Event::Permission(permission));
    let events = socket.events_until("permission").await;
    let text: String = events.iter().filter_map(|e| e["text"].as_str()).collect();
    assert_eq!(text, "Olá, mundo");
    let of = |kind: &str| events.iter().find(|e| e["type"] == kind).cloned().unwrap_or(Value::Null);
    assert_eq!(of("activity")["activity"]["label"], "Comando");
    assert_eq!(of("permission")["messageId"], "a1");

    // O retrato tem a resposta em andamento (mais nova que o disco) e o pedido pendente.
    let snapshot = desk.call(&token, "bootstrap", json!({})).send().await.json();
    let live = &snapshot["result"]["state"]["chats"][0]["messages"][0];
    assert_eq!(live["text"], "Olá, mundo");
    assert_eq!(live["permissions"][0]["status"], "pending");

    desk.hub.emit(Event::TurnEnded { chat: chat(), status: TurnStatus::Done });
    let done = socket.events_until("chat-done").await;
    assert!(done.iter().any(|e| e["type"] == "chat-done" && e["status"] == "done"));
}
