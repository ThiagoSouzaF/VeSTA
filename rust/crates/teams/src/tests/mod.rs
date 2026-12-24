//! O serviço contra um chat de mentira: cada turno fica aberto até o teste responder.

mod files;
mod remote;

use std::{collections::HashMap, fs, sync::Arc, time::Duration};

use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use vesta_contract::{
    ai::{Connection, Connections, Mode, Provider},
    chat::*,
    project::{Project, Projects},
    usage::Tokens,
};

use super::*;

/// Um turno esperando resposta.
struct Turn {
    chat: ChatHead,
    text: String,
    reply: oneshot::Sender<(TurnStatus, String, u64)>,
}

impl Turn {
    fn member(&self) -> &str {
        self.chat.extra["memberId"].as_str().unwrap()
    }

    fn done(self, text: &str, tokens: u64) {
        self.reply.send((TurnStatus::Done, text.into(), tokens)).unwrap();
    }
}

struct App {
    hub: Hub,
    store: Store,
    turns: mpsc::UnboundedReceiver<Turn>,
    dir: tempfile::TempDir,
}

type Open = Arc<Mutex<HashMap<String, oneshot::Sender<(TurnStatus, String, u64)>>>>;

fn fake_services(hub: &Hub, store: &Store, turns: mpsc::UnboundedSender<Turn>, project: Project) {
    hub.serve(|_: Connections| async {
        let installed = |provider| Connection { provider, exe: Some("ia".into()), ..Default::default() };
        Ok(vec![installed(Provider::Claude), installed(Provider::Codex)])
    });
    hub.serve(move |_: Projects| {
        let list = vec![project.clone()];
        async move { Ok(list) }
    });
    let s = store.clone();
    hub.serve(move |new: CreateChat| {
        let chat = ChatHead {
            id: new_id(),
            provider: new.provider,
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
    let open = Open::default();
    let stopping = open.clone();
    hub.serve(move |ask: AskChat| {
        let (reply, answer) = oneshot::channel();
        let (stop, stopped) = oneshot::channel();
        let chat = s.chat(&ask.chat).unwrap();
        open.lock().unwrap().insert(ask.chat, stop);
        turns.send(Turn { chat, text: ask.text, reply }).ok();
        async move {
            let (status, text, tokens) = tokio::select! {
                Ok(answer) = answer => answer,
                Ok(stop) = stopped => stop,
            };
            let usage = Some(Tokens { input_tokens: tokens, ..Default::default() });
            Ok(Arc::new(Message { role: Role::Assistant, status, text, usage, ..Default::default() }))
        }
    });
    hub.serve(move |StopChat(chat)| {
        if let Some(stop) = stopping.lock().unwrap().remove(&chat) {
            stop.send((TurnStatus::Cancelled, String::new(), 0)).ok();
        }
        async { Ok(()) }
    });
}

fn app_in(dir: tempfile::TempDir) -> App {
    let store = Store::open(&dir.path().join("vesta.db")).unwrap();
    let hub = Hub::new(tokio::runtime::Handle::current());
    let folder = dir.path().join("projeto");
    fs::create_dir_all(&folder).unwrap();
    let project = Project {
        id: "p1".into(),
        name: "Site".into(),
        path: folder.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let (sender, turns) = mpsc::unbounded_channel();
    fake_services(&hub, &store, sender, project);
    mount(&hub, &store, &dir.path().join("dados")).unwrap();
    App { hub, store, turns, dir }
}

fn app() -> App {
    app_in(tempfile::tempdir().unwrap())
}

fn input() -> TeamInput {
    TeamInput {
        name: "Time do site".into(),
        project_id: "p1".into(),
        goal: "Página de contato".into(),
        members: templates().remove(0).members,
        ..Default::default()
    }
}

impl App {
    async fn create(&self, input: TeamInput) -> Team {
        self.hub.ask(SaveTeam { id: None, input }).await.unwrap()
    }

    async fn team(&self) -> Team {
        self.hub.ask(Teams).await.unwrap().remove(0)
    }

    async fn turn(&mut self) -> Turn {
        tokio::time::timeout(Duration::from_secs(20), self.turns.recv()).await.unwrap().unwrap()
    }

    async fn until(&self, done: impl Fn(&Team) -> bool) -> Team {
        for _ in 0..500 {
            let team = self.team().await;
            if done(&team) {
                return team;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("a equipe não chegou lá: {:#?}", self.team().await);
    }

    async fn send(&self, turn: &Turn, to: &str, kind: &str) -> Result<Value> {
        let chat = turn.chat.id.clone();
        let request = TeamSend { chat, to: to.into(), text: "Posso juntar?".into(), kind: kind.into() };
        self.hub.ask(request).await
    }

    async fn task(&self, turn: &Turn, to: &str) -> Result<Value> {
        let chat = turn.chat.id.clone();
        let request = TeamNewTask { chat, to: to.into(), title: "Formulário".into(), detail: String::new() };
        self.hub.ask(request).await
    }

    async fn move_to(&self, turn: &Turn, column: &str, reviewer: &str) -> Result<Value> {
        let (chat, column, reviewer) = (turn.chat.id.clone(), column.into(), reviewer.into());
        self.hub.ask(TeamMoveTask { chat, id: "t1".into(), column, note: String::new(), reviewer }).await
    }
}

#[tokio::test]
async fn a_full_round_goes_from_the_goal_to_the_review_and_back_to_the_person() {
    let mut app = app();
    let id = app.create(input()).await.id;
    app.hub.ask(StartTeam(id.clone())).await.unwrap();

    let lead = app.turn().await;
    assert_eq!((lead.member(), lead.chat.mode, lead.chat.memory), ("lider", Mode::Read, true));
    assert!(!lead.chat.is_listed());
    assert!(lead.text.contains("Objetivo: Página de contato") && lead.text.contains("vesta_team_task"));
    assert_eq!(app.task(&lead, "dev").await.unwrap(), json!({ "tarefa": "T1", "com": "Dev" }));

    let dev = app.turn().await;
    assert_eq!(dev.member(), "dev");
    assert!(dev.text.contains("T1 [A fazer] Formulário") && !dev.text.contains("vesta_team_task"));
    assert!(app.task(&dev, "Revisor").await.unwrap_err().to_string().contains("Só o líder"));
    assert!(app.send(&dev, "Fulano", "").await.unwrap_err().to_string().contains("Ninguém"));
    app.move_to(&dev, "revisao", "Revisor").await.unwrap();
    // Dois de cada vez: o revisor só entra quando alguém termina.
    assert!(app.turns.try_recv().is_err());
    dev.done("Fiz.\nFormulário pronto.", 300);

    let review = app.turn().await;
    assert_eq!(review.member(), "revisor");
    assert!(review.text.contains("T1 pronta para revisão"));
    app.move_to(&review, "feito", "").await.unwrap();
    assert!(app.move_to(&review, "a_fazer", "").await.unwrap_err().to_string().contains("quem revisa"));
    review.done("Aprovado.", 10);

    app.send(&lead, "voce", "sim").await.unwrap();
    let chat = lead.chat.id.clone();
    lead.done("Pedi o sim.", 5);
    let team = app.until(|t| !t.busy()).await;
    assert_eq!((team.tasks[0].column, team.asks[0].kind), (Column::Done, AskKind::Human));
    let dev = team.member("dev").unwrap();
    assert_eq!((dev.tokens, dev.last_line.as_str()), (300, "Formulário pronto."));
    assert_eq!(team.spent.tokens, 315);
    assert!(app.turns.try_recv().is_err(), "quem espera a pessoa não acorda");

    let ask = team.asks[0].id.clone();
    let answer =
        |ask| AnswerAsk { team: id.clone(), ask, text: "Pode".into(), decision: Some(AskDecision::Yes) };
    app.hub.ask(answer(ask.clone())).await.unwrap();
    let again = app.turn().await;
    assert_eq!(again.chat.id, chat, "o mesmo chat de antes");
    assert!(again.text.contains("Você (resposta): Pode"));
    assert!(app.hub.ask(answer(ask)).await.is_err());

    app.hub.ask(DeleteTeam(id.clone())).await.unwrap_err();
    again.done("Fim.", 0);
    app.until(|t| !t.busy()).await;
    app.hub.ask(DeleteTeam(id)).await.unwrap();
    assert!(app.store.chat(&chat).unwrap().is_listed(), "o chat volta para Conversas");
}

#[tokio::test]
async fn the_limits_pause_and_stopping_interrupts() {
    let mut app = app();
    let id = app.create(TeamInput { budget: 50, ..input() }).await.id;
    app.hub.ask(StartTeam(id.clone())).await.unwrap();
    app.turn().await.done("Gastei.", 80);
    let team = app.until(|t| t.status == TeamStatus::Paused).await;
    assert!(team.messages.last().unwrap().text.contains("teto de tokens"));

    app.hub.ask(SaveTeam { id: Some(id.clone()), input: TeamInput { budget: 0, ..input() } }).await.unwrap();
    app.hub.ask(StartTeam(id.clone())).await.unwrap();
    let say = SayToMember { team: id.clone(), member: "dev".into(), text: "Comece".into() };
    app.hub.ask(say).await.unwrap();
    let dev = app.turn().await;
    assert_eq!(dev.member(), "dev");
    let change = SaveTeam { id: Some(id.clone()), input: input() };
    assert!(app.hub.ask(change).await.unwrap_err().to_string().contains("Espere"));
    app.hub.ask(StopTeam(id.clone())).await.unwrap();
    let team = app.until(|t| !t.busy()).await;
    assert_eq!(team.status, TeamStatus::Stopped);
    assert!(team.messages.last().unwrap().text.contains("parou no meio do turno"));
}

#[tokio::test]
async fn reopening_frees_everyone_and_keeps_what_an_imported_team_had() {
    let dir = tempfile::tempdir().unwrap();
    let old = json!({
        "id": "t1", "name": "Antiga", "projectId": "p1", "goal": "g", "status": "running", "memory": false,
        "futuro": { "a": 1 },
        "members": [
            { "id": "lider", "name": "Líder", "provider": "claude", "mode": "read", "lead": true, "busy": true,
              "chatId": null, "job": null, "place": "pc", "x": 0.5, "y": 0.4, "novoNoMembro": 2 },
            { "id": "dev", "name": "Dev", "provider": "codex", "mode": "edit", "place": "vps-1",
              "lastReply": "ok" },
        ],
        "tasks": [{ "id": "T1", "title": "x", "assignee": "dev", "column": "doing", "peso": 3 }],
        "messages": [{ "id": "m", "at": 5, "from": null, "to": null, "kind": "note", "text": "n", "held": true }],
        "asks": [{ "id": "a", "from": "lider", "kind": "ask", "status": "open", "origem": "x" }],
        "visual": { "version": 1, "name": "Arte", "background": "<svg/>", "enabled": true },
    });
    Store::open(&dir.path().join("vesta.db")).unwrap().save_doc(KIND, "t1", &old).unwrap();
    let mut app = app_in(dir);
    app.hub.serve(|_: vesta_contract::places::PlaceBriefs| async { Ok(Vec::new()) });

    let team = app.team().await;
    assert_eq!(team.status, TeamStatus::Paused);
    assert!(!team.busy() && team.messages.last().unwrap().text.contains("fechou"));
    assert!(app.hub.ask(StartTeam("t1".into())).await.unwrap_err().to_string().contains("não existe mais"));

    app.hub.ask(ToggleTeamVisual { team: "t1".into(), enabled: false }).await.unwrap();
    let saved: Value = app.store.doc(KIND, "t1").unwrap().unwrap();
    for (path, value) in [
        ("/futuro/a", json!(1)),
        ("/members/0/novoNoMembro", json!(2)),
        ("/members/1/lastReply", json!("ok")),
        ("/members/1/place", json!("vps-1")),
        ("/tasks/0/peso", json!(3)),
        ("/messages/0/held", json!(true)),
        ("/asks/0/origem", json!("x")),
        ("/visual/background", json!("<svg/>")),
        ("/visual/enabled", json!(false)),
    ] {
        assert_eq!(saved.pointer(path), Some(&value), "{path}");
    }

    // Depois de trocar o lugar, a equipe retoma do quadro, sem repetir o objetivo nem o que era só nota.
    let mut input = team.input();
    input.members[1].place = HERE.into();
    app.hub.ask(SaveTeam { id: Some("t1".into()), input }).await.unwrap();
    app.hub.ask(StartTeam("t1".into())).await.unwrap();
    let say = SayToMember { team: "t1".into(), member: "dev".into(), text: "Siga".into() };
    app.hub.ask(say).await.unwrap();
    let turn = app.turn().await;
    assert_eq!((turn.member(), turn.chat.memory), ("dev", false));
    assert!(turn.text.contains("T1 [Fazendo] x"));
}
