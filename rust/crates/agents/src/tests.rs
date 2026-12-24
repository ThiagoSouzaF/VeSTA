//! O serviço contra um chat de mentira, que responde o que o teste mandar.

use std::{collections::VecDeque, fs, sync::Arc, time::Duration};

use anyhow::Context as _;
use chrono::{Local, TimeZone};
use tokio::{sync::Semaphore, time::Instant};
use vesta_contract::{
    ai::{Connection, Connections, Mode, Provider},
    chat::*,
    project::{Project, Projects},
    skills::{ReadSkill, SkillDetail, SkillMeta},
};

use super::*;

/// 2026-12-23, 08:00.
fn start_time() -> i64 {
    Local.with_ymd_and_hms(2026, 12, 23, 8, 0, 0).unwrap().timestamp_millis()
}

#[derive(Default)]
struct Script {
    replies: Mutex<VecDeque<(TurnStatus, String)>>,
    asked: Mutex<Vec<(ChatHead, String)>>,
    /// Uma licença para cada resposta; sem licença, o turno fica aberto.
    held: Option<Semaphore>,
}

struct App {
    hub: Hub,
    store: Store,
    script: Arc<Script>,
    dir: tempfile::TempDir,
}

fn fake_services(hub: &Hub, store: &Store, script: &Arc<Script>, project: Project) {
    hub.serve(|_: Connections| async {
        Ok(vec![Connection { provider: Provider::Claude, exe: Some("claude".into()), ..Default::default() }])
    });
    hub.serve(move |_: Projects| {
        let list = vec![project.clone()];
        async move { Ok(list) }
    });
    hub.serve(|ReadSkill(_)| async {
        Ok(SkillDetail {
            meta: SkillMeta { enabled: true, ..Default::default() },
            text: "---\nname: rev\n---\nRevise tudo.".into(),
            original: None,
            files: Vec::new(),
        })
    });
    let s = store.clone();
    hub.serve(move |new: CreateChat| {
        let chat = ChatHead {
            id: new_id(),
            title: new.title,
            model: new.model,
            mode: new.mode,
            memory: !new.forget,
            extra: new.extra,
            ..Default::default()
        };
        let saved = s.save_chat(&chat).map(|()| chat);
        async move { saved }
    });
    let s = store.clone();
    hub.serve(move |GetChat(id)| {
        let found = s.chat(&id);
        async move { found }
    });
    let s = store.clone();
    hub.serve(move |m: Messages| {
        let page = s.messages(&m.chat, m.before, m.limit);
        async move { page }
    });
    let (s, script, events) = (store.clone(), script.clone(), hub.clone());
    hub.serve(move |ask: AskChat| {
        let (store, script, hub) = (s.clone(), script.clone(), events.clone());
        async move {
            script.asked.lock().unwrap().push((store.chat(&ask.chat)?, ask.text));
            if let Some(held) = &script.held {
                held.acquire().await?.forget();
            }
            let (status, text) = script.replies.lock().unwrap().pop_front().context("sem resposta")?;
            let reply = Message { id: new_id(), role: Role::Assistant, status, text, ..Default::default() };
            store.save_message(&ask.chat, &reply)?;
            hub.emit(Event::TurnEnded { chat: ask.chat, status });
            Ok(Arc::new(reply))
        }
    });
}

fn app_with(script: Script, prepare: impl FnOnce(&Store)) -> App {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("vesta.db")).unwrap();
    prepare(&store);
    let hub = Hub::new(tokio::runtime::Handle::current());
    let script = Arc::new(script);
    let folder = dir.path().join("projeto");
    fs::create_dir_all(&folder).unwrap();
    let project = Project {
        id: "p1".into(),
        name: "Site".into(),
        path: folder.to_string_lossy().into_owned(),
        ..Default::default()
    };
    fake_services(&hub, &store, &script, project);
    let (base, started) = (start_time(), Instant::now());
    let now: Now = Arc::new(move || base + started.elapsed().as_millis() as i64);
    mount_with(&hub, &store, dir.path(), dir.path().to_owned(), now).unwrap();
    App { hub, store, script, dir }
}

fn app(replies: &[&str]) -> App {
    let replies = replies.iter().map(|r| (TurnStatus::Done, r.to_string())).collect();
    app_with(Script { replies: Mutex::new(replies), ..Default::default() }, |_| {})
}

fn input() -> AgentInput {
    AgentInput { name: "Revisão".into(), prompt: "Revise".into(), ..Default::default() }
}

impl App {
    async fn create(&self, input: AgentInput) -> Agent {
        self.hub.ask(SaveAgent { id: None, input }).await.unwrap()
    }

    async fn agent(&self) -> Agent {
        self.hub.ask(Agents).await.unwrap().remove(0)
    }

    async fn until(&self, done: impl Fn(&Agent) -> bool) -> Agent {
        for _ in 0..1000 {
            let agent = self.agent().await;
            if done(&agent) {
                return agent;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("o agent não chegou lá: {:#?}", self.agent().await);
    }

    async fn finished(&self) -> Agent {
        self.until(|a| !a.runs.is_empty() && !a.is_running()).await
    }
}

#[tokio::test(start_paused = true)]
async fn a_run_corrects_itself_and_another_ai_checks_it_in_a_copy() {
    let app = app(&[
        "Lição: rode o build\nVeredito: parcial",
        "Resumo: feito\nVeredito: ok",
        "Conferência: falhou: não abre",
        "Resumo: agora abre\nVeredito: ok",
        "Conferência: ok",
    ]);
    let input = AgentInput {
        project_id: Some("p1".into()),
        memory: false,
        skills: false,
        skill_names: vec!["rev".into()],
        criteria: vec!["abre".into()],
        ..input()
    };
    let agent = app.create(input).await;
    let started = app.hub.ask(RunAgent(agent.id)).await.unwrap();
    let agent = app.finished().await;
    let run = &agent.runs[0];
    assert_eq!(
        (run.status, run.verdict, run.check),
        (RunStatus::Ok, Some(Verdict::Ok), Some(CheckResult::Ok))
    );
    assert_eq!((run.attempts, run.summary.as_str()), (3, "agora abre"));
    assert_eq!(run.chat_id.as_deref(), Some(started.chat.as_str()));
    assert_eq!((agent.lessons[0].status, agent.unseen), (LessonStatus::Kept, 1));

    let asked = app.script.asked.lock().unwrap();
    let (work, first) = &asked[0];
    assert!(first.contains("<skill nome=\"rev\">\nRevise tudo.\n</skill>") && first.contains("projeto Site"));
    assert_eq!(work.extra["agentId"], agent.id.as_str());
    assert_eq!(work.extra["skills"], false);
    assert!(!app.store.chat(&work.id).unwrap().memory);
    assert_eq!(asked[1].0.id, work.id, "a correção é no mesmo chat");
    let (check, _) = &asked[2];
    assert_ne!(check.id, work.id);
    assert_eq!((check.mode, check.extra["agentCheck"].as_str()), (Mode::Edit, Some(run.id.as_str())));
    let copy = std::path::PathBuf::from(check.extra["workdir"].as_str().unwrap());
    assert!(copy.starts_with(app.dir.path()) && !copy.exists(), "a cópia é apagada");
    assert!(asked[3].1.contains("conferência independente"));
}

#[tokio::test(start_paused = true)]
async fn only_one_run_at_a_time_and_a_stopped_one_is_not_retried() {
    let script = Script {
        replies: Mutex::new([(TurnStatus::Cancelled, String::new())].into()),
        held: Some(Semaphore::new(0)),
        ..Default::default()
    };
    let app = app_with(script, |_| {});
    let schedule = Schedule { kind: ScheduleKind::Daily, time: "07:00".into(), ..Default::default() };
    let id = app.create(AgentInput { schedule, ..input() }).await.id;
    app.hub.ask(RunAgent(id.clone())).await.unwrap();
    assert!(app.hub.ask(RunAgent(id.clone())).await.unwrap_err().to_string().contains("já está rodando"));
    assert!(app.hub.ask(DeleteAgent(id.clone())).await.is_err());
    app.script.held.as_ref().unwrap().add_permits(1);
    let agent = app.finished().await;
    assert!(agent.runs[0].stopped && agent.retry_at.is_none());
    assert_eq!(agent.runs[0].error, "Você parou a execução.");
}

#[tokio::test(start_paused = true)]
async fn the_clock_runs_on_time_and_tries_a_problem_again() {
    let app = app(&["Veredito: precisa de você", "Veredito: ok"]);
    let schedule = Schedule { kind: ScheduleKind::Daily, time: "09:00".into(), ..Default::default() };
    app.create(AgentInput { schedule: schedule.clone(), ..input() }).await;
    tokio::time::sleep(Duration::from_secs(3599)).await;
    assert!(app.agent().await.runs.is_empty(), "antes da hora, nada");
    tokio::time::sleep(Duration::from_secs(5)).await;
    let agent = app.finished().await;
    assert_eq!((agent.runs.len(), agent.runs[0].trigger), (1, Trigger::Schedule));

    tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
    let agent = app.until(|a| a.runs.len() == 2 && !a.is_running()).await;
    assert_eq!(agent.runs[0].status, RunStatus::Ok);
}

#[tokio::test(start_paused = true)]
async fn opening_closes_the_left_run_and_catches_up_the_missed_time() {
    let script = Script {
        replies: Mutex::new([(TurnStatus::Done, "Veredito: ok".into())].into()),
        ..Default::default()
    };
    let app = app_with(script, |store| {
        let old = serde_json::json!({
            "id": "a1", "name": "Antigo", "prompt": "p", "provider": "claude", "enabled": true, "catchUp": true,
            "schedule": { "kind": "daily", "time": "07:00", "days": [], "hours": 4 },
            "nextRunAt": start_time() - 3_600_000,
            "runs": [{ "id": "r", "at": 1, "endedAt": null, "trigger": "manual", "status": "running", "chatId": "c" }],
        });
        store.save_doc(KIND, "a1", &old).unwrap();
    });
    let agent = app.until(|a| a.runs.len() == 2 && !a.is_running()).await;
    assert_eq!((agent.runs[0].trigger, agent.runs[0].status), (Trigger::CatchUp, RunStatus::Ok));
    assert!(agent.runs[1].error.contains("fechou"));
}

#[tokio::test(start_paused = true)]
async fn a_missing_ai_is_recorded_and_a_later_turn_still_teaches() {
    let app = app(&["Veredito: ok"]);
    let id = app.create(AgentInput { provider: Provider::Codex, ..input() }).await.id;
    assert!(app.hub.ask(RunAgent(id.clone())).await.unwrap_err().to_string().contains("não está instalada"));
    app.hub.ask(SaveAgent { id: Some(id.clone()), input: input() }).await.unwrap();
    let started = app.hub.ask(RunAgent(id.clone())).await.unwrap();
    app.finished().await;

    let text = "Lição: use a porta 5173".into();
    let reply = Message { id: new_id(), role: Role::Assistant, text, ..Default::default() };
    app.store.save_message(&started.chat, &reply).unwrap();
    app.hub.emit(Event::TurnEnded { chat: started.chat.clone(), status: TurnStatus::Done });
    let agent = app.until(|a| !a.lessons.is_empty()).await;
    assert_eq!((agent.lessons[0].from.as_str(), agent.lessons[0].status), ("chat", LessonStatus::Pending));

    app.hub.ask(DeleteAgent(id)).await.unwrap();
    assert!(app.hub.ask(Agents).await.unwrap().is_empty());
    assert!(app.store.chat(&started.chat).unwrap().is_listed(), "o chat volta para Conversas");
}
