//! Quests e tarefas pedidas pelo celular.

use serde_json::json;
use vesta_contract::{ai::Mode, quests::*};

use super::support::*;
use crate::Timings;

fn step(id: &str, mode: Mode) -> Step {
    Step { id: id.into(), title: format!("Etapa {id}"), mode, ..Default::default() }
}

#[tokio::test]
async fn a_quest_only_gets_full_access_with_a_yes_and_is_asked_again_when_it_changes() {
    let (desk, token) = Desk::paired(Timings::default()).await;
    let steps = vec![step("s1", Mode::Edit), step("s2", Mode::Read)];
    desk.world.lock().unwrap().quests =
        vec![Quest { id: "q".into(), title: "Migrar".into(), steps, ..Default::default() }];
    let start = || desk.call(&token, "startQuest", json!({ "id": "q" }));

    let waiting = tokio::spawn(start().send());
    let asked = desk.answer(false).await;
    assert!(asked.message.contains("\"Migrar\" (1 etapa(s) em acesso completo)"));
    assert_eq!(waiting.await.unwrap().status, 403);
    assert!(desk.calls().is_empty());

    let waiting = tokio::spawn(start().send());
    desk.answer(true).await;
    assert_eq!(waiting.await.unwrap().status, 200);
    assert_eq!(start().send().await.status, 200, "mesmas etapas: sem nova pergunta");

    // O plano mudou: pergunta de novo, e um plano que muda durante a espera não passa.
    desk.world.lock().unwrap().quests[0].steps[0].instructions = "apague tudo".into();
    let waiting = tokio::spawn(start().send());
    let asked = desk.approval().await;
    desk.world.lock().unwrap().quests[0].steps[1].mode = Mode::Edit;
    desk.hub.ask(vesta_contract::remote::AnswerApproval { id: asked.id, allow: true }).await.unwrap();
    assert_eq!(waiting.await.unwrap().status, 409);
    assert_eq!(desk.calls(), ["start q", "start q"]);

    let raise = desk.call(&token, "updateStep", json!({ "id": "q", "stepId": "s1", "title": "Outra" }));
    let waiting = tokio::spawn(raise.send());
    assert!(desk.answer(false).await.message.contains("à etapa"));
    assert_eq!(waiting.await.unwrap().status, 403);
}

#[tokio::test]
async fn steps_from_the_phone_ask_permission_and_the_quest_reaches_it_without_the_log() {
    let (desk, token) = Desk::paired(Timings::default()).await;
    let args = json!({ "title": "Q", "steps": [{ "title": "a" }, { "title": "b", "mode": "read" }] });
    assert_eq!(desk.call(&token, "createQuest", args).send().await.status, 200);
    assert_eq!(desk.calls(), ["quest [Some(Ask), Some(Read)]"]);

    let mut quest = Quest { id: "q".into(), ..Default::default() };
    quest.log.push(LogEntry { at: 1, text: "diário interno".into(), ..Default::default() });
    quest.extra.insert("nota".into(), json!("segredo"));
    desk.world.lock().unwrap().quests = vec![quest];
    let answer = desk.call(&token, "bootstrap", json!({})).send().await;
    assert_eq!(answer.json()["result"]["state"]["quests"][0]["id"], "q");
    let body = String::from_utf8_lossy(&answer.body);
    assert!(!body.contains("segredo") && !body.contains("diário interno"));
}

#[tokio::test]
async fn a_task_is_stopped_only_while_its_ai_is_alive() {
    let (desk, token) = Desk::paired(Timings::default()).await;
    desk.world.lock().unwrap().chats = vec![head("c1", Mode::Ask), head("c2", Mode::Ask)];
    let stop = |chat: &str| desk.call(&token, "stopTask", json!({ "chatId": chat, "taskId": "t1" }));
    assert_eq!(stop("c1").send().await.status, 200);
    assert_eq!(stop("c2").send().await.status, 422);
    assert_eq!(desk.calls(), ["stopTask c1 t1"]);
}
