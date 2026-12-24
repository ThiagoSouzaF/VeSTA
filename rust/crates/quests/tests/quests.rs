//! O serviço inteiro contra um chat de mentira: os mesmos pedidos que a tela faz, e o fim de cada turno por evento.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::json;
use tokio::runtime::Handle;
use vesta_contract::{
    Event,
    ai::{Connection, Connections, Provider},
    chat::*,
    memory::{Note, SaveNote},
    new_id,
    project::Projects,
    quests::*,
    settings::{GetSettings, Settings},
};
use vesta_hub::Hub;
use vesta_store::Store;

type Sent = Arc<Mutex<Vec<(String, String)>>>;

struct World {
    hub: Hub,
    store: Store,
    sent: Sent,
    _dir: tempfile::TempDir,
}

fn world_with(before: impl FnOnce(&Store)) -> World {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("vesta.db")).unwrap();
    before(&store);
    let hub = Hub::new(Handle::current());
    let sent = Sent::default();
    fake(&hub, &store, sent.clone());
    vesta_quests::mount(&hub, &store).unwrap();
    World { hub, store, sent, _dir: dir }
}

fn fake(hub: &Hub, store: &Store, sent: Sent) {
    let s = store.clone();
    hub.serve(move |new: CreateChat| {
        let store = s.clone();
        async move {
            let chat = ChatHead {
                id: new_id(),
                provider: new.provider,
                model: new.model,
                mode: new.mode,
                title: new.title,
                project_id: new.project_id,
                memory: !new.forget,
                extra: new.extra,
                ..Default::default()
            };
            store.save_chat(&chat)?;
            Ok(chat)
        }
    });
    hub.serve(move |m: SendMessage| {
        sent.lock().unwrap().push((m.chat, m.text));
        async { Ok(()) }
    });
    hub.serve(|_: StopChat| async { Ok(()) });
    hub.serve(|_: Running| async { Ok(Vec::new()) });
    hub.serve(|_: Connections| async {
        let on = |provider| Connection { provider, exe: Some("x".into()), ..Default::default() };
        Ok(vec![on(Provider::Claude), on(Provider::Codex)])
    });
    hub.serve(|_: Projects| async { Ok(Vec::new()) });
    hub.serve(|_: GetSettings| async { Ok(Settings::default()) });
    hub.serve(|_: SaveNote| async { Ok(Note::default()) });
}

fn world() -> World {
    world_with(|_| {})
}

impl World {
    fn sent(&self) -> Vec<(String, String)> {
        self.sent.lock().unwrap().clone()
    }

    fn answer(&self, chat: &str, text: &str, status: TurnStatus) {
        let message =
            Message { id: new_id(), role: Role::Assistant, text: text.into(), status, ..Default::default() };
        self.store.save_message(chat, &message).unwrap();
        self.hub.emit(Event::TurnEnded { chat: chat.into(), status });
    }

    async fn until(&self, id: &str, done: impl Fn(&Quest) -> bool) -> Quest {
        for _ in 0..500 {
            let q = self.hub.ask(GetQuest(id.into())).await.unwrap();
            if done(&q) {
                return q;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("a quest não chegou ao estado esperado");
    }
}

fn spec(id: &str, deps: &[&str]) -> StepSpec {
    StepSpec {
        id: Some(id.into()),
        title: Some(format!("Etapa {id}")),
        instructions: Some("faça".into()),
        depends_on: Some(deps.iter().map(|d| d.to_string()).collect()),
        ..Default::default()
    }
}

fn new_quest(steps: Vec<StepSpec>) -> CreateQuest {
    CreateQuest(NewQuest { title: "Site".into(), goal: "no ar".into(), steps, ..Default::default() })
}

#[tokio::test]
async fn steps_run_in_order_handing_over_results_until_the_quest_is_done() {
    let w = world();
    let q = w.hub.ask(new_quest(vec![spec("s1", &[]), spec("s2", &["s1"])])).await.unwrap();
    let lead = w.store.chat(q.lead_chat_id.as_deref().unwrap()).unwrap();
    assert!(!lead.memory && !lead.is_listed());

    let q = w.hub.ask(StartQuest(q.id)).await.unwrap();
    assert_eq!((q.steps[0].status, q.steps[1].status), (StepStatus::Running, StepStatus::Pending));
    let first = q.steps[0].chat_id.clone().unwrap();
    assert_eq!(w.store.chat(&first).unwrap().extra["stepId"], "s1");

    w.answer(&first, "feito\n## Resultado\ncriei o index\n## Outra\nnão entra", TurnStatus::Done);
    let q = w.until(&q.id, |q| q.steps[1].status == StepStatus::Running).await;
    assert_eq!(q.steps[0].result, "criei o index");
    let sent = w.sent();
    assert!(sent[1].1.contains("handoff") && sent[1].1.contains("criei o index"));

    let brief = w.hub.ask(QuestBrief { chat: lead.id }).await.unwrap().unwrap();
    assert!(brief.contains("1/2 etapas") && brief.contains("vesta-quest"));
    assert_eq!(w.hub.ask(QuestBrief { chat: first }).await.unwrap(), None);

    w.answer(q.steps[1].chat_id.as_deref().unwrap(), "pronto", TurnStatus::Done);
    let q = w.until(&q.id, |q| q.status == QuestStatus::Done).await;
    assert!(q.summary.contains("2 etapa(s)"));
}

#[tokio::test]
async fn a_failed_step_pauses_the_quest_until_it_is_changed_and_retried() {
    let w = world();
    let q = w.hub.ask(new_quest(vec![spec("s1", &[])])).await.unwrap();
    let q = w.hub.ask(StartQuest(q.id)).await.unwrap();
    let chat = q.steps[0].chat_id.clone().unwrap();
    w.answer(&chat, "", TurnStatus::Error);
    let q = w.until(&q.id, |q| q.status == QuestStatus::Paused).await;
    assert_eq!(q.pause_reason, Some(PauseReason::Error));

    let change = StepSpec { provider: Some(Provider::Codex), ..Default::default() };
    let request = UpdateStep { id: q.id.clone(), step: "s1".into(), change, by: "chat da quest".into() };
    let q = w.hub.ask(request).await.unwrap();
    assert_eq!(q.steps[0].chat_id, None, "outra IA abre outro chat");
    let q = w.hub.ask(RetryStep { id: q.id, step: "s1".into() }).await.unwrap();
    assert_eq!((q.status, q.steps[0].status), (QuestStatus::Running, StepStatus::Running));
    assert_eq!(q.steps[0].attempts, 2);
    // A resposta do chat antigo chega tarde e não vale mais.
    w.answer(&chat, "atrasada", TurnStatus::Done);
    let q = w.hub.ask(CancelQuest(q.id)).await.unwrap();
    assert_eq!((q.status, q.steps[0].status), (QuestStatus::Cancelled, StepStatus::Skipped));
}

#[tokio::test]
async fn the_plan_comes_from_an_ai_and_starts_by_itself_when_asked() {
    let w = world();
    let request = NewQuest {
        title: "Site".into(),
        goal: "no ar".into(),
        planner: Some((Provider::Claude, String::new())),
        auto_start: true,
        ..Default::default()
    };
    let q = w.hub.ask(CreateQuest(request)).await.unwrap();
    let lead = q.lead_chat_id.clone().unwrap();
    assert!(q.planning_running());
    assert_eq!(w.hub.ask(QuestBrief { chat: lead.clone() }).await.unwrap(), None);
    assert!(w.hub.ask(StartQuest(q.id.clone())).await.is_err());

    let reply = "Plano:\n```json\n{\"steps\":[\
        {\"id\":\"b\",\"title\":\"Revisar\",\"instructions\":\"reveja\",\"provider\":\"gemini\",\"kind\":\"review\",\"dependsOn\":[\"a\"]},\
        {\"id\":\"a\",\"title\":\"Fazer\",\"instructions\":\"faça\",\"provider\":\"chatgpt\"},]}\n```";
    w.answer(&lead, reply, TurnStatus::Done);
    let q = w.until(&q.id, |q| q.status == QuestStatus::Running && q.progress().running == 1).await;
    assert_eq!(q.steps[0].title, "Fazer", "as dependências vêm primeiro");
    assert_eq!(q.steps[0].provider, Provider::Codex);
    assert_eq!(q.steps[1].provider, Provider::Claude);
    assert_eq!(q.planning.unwrap().warnings.len(), 1);
}

#[tokio::test]
async fn plans_with_cycles_and_edits_of_finished_work_are_refused() {
    let w = world();
    let cyclic = vec![spec("s1", &["s2"]), spec("s2", &["s1"])];
    assert!(w.hub.ask(new_quest(cyclic)).await.unwrap_err().to_string().contains("ciclo"));

    let q = w.hub.ask(new_quest(vec![spec("s1", &[]), spec("s2", &["s1"]), spec("s3", &["s2"])])).await;
    let q = q.unwrap();
    let q = w.hub.ask(RemoveStep { id: q.id, step: "s2".into(), by: String::new() }).await.unwrap();
    assert_eq!(q.steps[1].depends_on, ["s1"]);
    let q = w.hub.ask(StartQuest(q.id)).await.unwrap();
    let change = StepSpec { title: Some("outro".into()), ..Default::default() };
    let request = UpdateStep { id: q.id.clone(), step: "s1".into(), change, by: String::new() };
    assert!(w.hub.ask(request).await.unwrap_err().to_string().contains("está rodando"));
    assert!(w.hub.ask(DeleteQuest(q.id)).await.is_err());
}

#[tokio::test]
async fn an_imported_quest_keeps_unknown_fields_and_reopens_paused() {
    let old = json!({
        "id": "q1", "title": "Antiga", "goal": "g", "guidelines": "", "projectId": null, "status": "running",
        "maxParallel": 2, "summary": "", "pauseReason": null, "planning": null, "leadChatId": null,
        "createdAt": 1, "updatedAt": 1, "novidade": {"x": 1}, "log": [{"at": 1, "text": "oi"}],
        "steps": [{"id": "s1", "title": "t", "instructions": "i", "provider": "opencode", "model": "",
            "mode": "edit", "dependsOn": [], "kind": "work", "status": "running", "chatId": "c", "result": "",
            "startedAt": 1, "endedAt": null, "attempts": 1, "nota": "fica"}],
    });
    let w = world_with(|store| store.save_doc("quests", "q1", &old).unwrap());
    let list = w.hub.ask(Quests).await.unwrap();
    assert_eq!((list[0].status, list[0].steps[0].status), (QuestStatus::Paused, StepStatus::Error));
    let saved: serde_json::Value = w.store.doc("quests", "q1").unwrap().unwrap();
    assert_eq!((&saved["novidade"]["x"], &saved["steps"][0]["nota"]), (&json!(1), &json!("fica")));
}
