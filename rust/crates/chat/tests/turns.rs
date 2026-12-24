//! O serviço inteiro contra uma IA de mentira, pelos mesmos pedidos que a tela faz.

use std::{sync::Arc, time::Duration};

use tokio::{
    runtime::Handle,
    sync::{mpsc, oneshot},
};
use vesta_ai::{Answer, Ask, BackgroundTask, Control, Order, Session, Signal, Turn};
use vesta_contract::{
    Event,
    ai::Provider,
    attachments::{Attachment, AttachmentFolder, CommitAttachments},
    chat::*,
    memory::*,
    quests::QuestBrief,
    skills::{ExpandSkills, Expanded},
    systems::SystemFor,
    tools::{Toolbox, ToolsFor},
};
use vesta_hub::{Events, Hub};
use vesta_store::Store;

/// O lado da IA: o turno que ela recebeu, por onde fala e o que mandaram nela.
struct Fake {
    turn: Turn,
    say: mpsc::UnboundedSender<Signal>,
    orders: mpsc::UnboundedReceiver<Order>,
}

impl Fake {
    fn end(&self, text: &str, following: bool) {
        self.say.send(Signal::TurnEnded { text: text.into(), error: None, following }).unwrap();
    }
}

struct World {
    hub: Hub,
    store: Store,
    events: Events,
    ais: mpsc::UnboundedReceiver<Fake>,
    _dir: tempfile::TempDir,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("vesta.db")).unwrap();
    let hub = Hub::new(Handle::current());
    let (opened, ais) = mpsc::unbounded_channel();
    let start = Arc::new(move |turn| {
        let (say, signals) = mpsc::unbounded_channel();
        let (control, orders) = Control::new();
        opened.send(Fake { turn, say, orders }).unwrap();
        Ok(Session { signals, control })
    });
    vesta_desk::mount(&hub, &store).unwrap();
    around(&hub);
    vesta_chat::mount(&hub, &store, dir.path().into(), start).unwrap();
    World { events: hub.listen(), hub, store, ais, _dir: dir }
}

/// Os serviços em volta do chat, no mínimo que um turno pede deles.
fn around(hub: &Hub) {
    hub.serve(|r: MemoryContext| async move {
        let known = r.fresh && r.prompt.contains("lembra");
        let text = if known { "<memoria>\nazul\n</memoria>".into() } else { String::new() };
        Ok(Recall { text, detail: "Perfil".into() })
    });
    hub.serve(|_: MemoryEndpoint| async { Ok(None) });
    hub.serve(|_: MemoryTurnStarted| async { Ok(()) });
    hub.serve(|_: MemoryTurnEnded| async { Ok(()) });
    hub.serve(|_: MemoryHandoff| async { Ok(()) });
    hub.serve(|r: ExpandSkills| async { Ok(Expanded { text: r.text, ..Default::default() }) });
    hub.serve(|r: AttachmentFolder| async move { Ok(r.0) });
    hub.serve(|r: CommitAttachments| async move {
        Ok(r.ids
            .into_iter()
            .map(|id| Attachment { name: format!("{id}.txt"), id, ..Default::default() })
            .collect())
    });
    hub.serve(|_: QuestBrief| async { Ok(None) });
    hub.serve(|_: ToolsFor| async { Ok(Toolbox::default()) });
    hub.serve(|r: SystemFor| async move {
        let _ = r.chat;
        Ok(None)
    });
}

impl World {
    async fn chat(&self) -> String {
        self.hub.ask(CreateChat::default()).await.unwrap().id
    }
    async fn send(&mut self, chat: &str, text: &str) -> Fake {
        self.hub.ask(message(chat, text)).await.unwrap();
        self.ais.recv().await.unwrap()
    }
    /// Espera o evento que `pick` reconhecer.
    async fn until<T>(&mut self, mut pick: impl FnMut(Event) -> Option<T>) -> T {
        let find = async {
            loop {
                if let Some(found) = pick(self.events.recv().await.unwrap()) {
                    return found;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(10), find).await.expect("o evento não chegou")
    }
    async fn ended(&mut self) -> TurnStatus {
        let status =
            self.until(|e| if let Event::TurnEnded { status, .. } = e { Some(status) } else { None }).await;
        // O aviso sai um passo antes de o chat ficar livre.
        tokio::task::yield_now().await;
        status
    }
    fn last(&self, chat: &str) -> Arc<Message> {
        self.store.messages(chat, None, 1).unwrap().messages.pop().unwrap()
    }
}

fn message(chat: &str, text: &str) -> SendMessage {
    SendMessage { chat: chat.into(), text: text.into(), ..Default::default() }
}

#[tokio::test]
async fn memory_and_files_travel_with_the_message() {
    let mut w = world().await;
    let chat = w.chat().await;
    let ids = vec!["nota".to_string()];
    w.hub.ask(SendMessage { attachments: ids, ..message(&chat, "lembra da cor?") }).await.unwrap();
    let ai = w.ais.recv().await.unwrap();
    let prompt = &ai.turn.prompt;
    assert!(prompt.before.contains("azul") && prompt.before.ends_with("Mensagem do usuário:"));
    assert_eq!((prompt.text.as_str(), prompt.attachments[0].name.as_str()), ("lembra da cor?", "nota.txt"));
    let page = w.store.messages(&chat, None, 2).unwrap().messages;
    assert_eq!(page[0].attachments()[0].id, "nota");
    assert_eq!(page[1].activities[0].kind.as_deref(), Some("memory"));
}

#[tokio::test]
async fn an_answer_is_streamed_and_saved() {
    let mut w = world().await;
    let chat = w.chat().await;
    let ai = w.send(&chat, "  explique   o código ").await;
    assert_eq!(ai.turn.prompt, "explique   o código".into());
    assert!(w.hub.ask(message(&chat, "de novo")).await.is_err());

    ai.say.send(Signal::Session("s1".into())).unwrap();
    ai.say.send(Signal::Text("Olá".into())).unwrap();
    let running = Activity { id: Some("1".into()), status: TaskStatus::Running, ..Default::default() };
    ai.say.send(Signal::Activity(running)).unwrap();
    ai.end("Olá!", false);
    ai.say.send(Signal::Exited).unwrap();
    assert_eq!(w.until(|e| if let Event::Text { text, .. } = e { Some(text) } else { None }).await, "Olá");
    assert_eq!(w.ended().await, TurnStatus::Done);

    let head = w.hub.ask(GetChat(chat.clone())).await.unwrap();
    assert_eq!((head.title.as_str(), head.session_id.as_deref()), ("explique o código", Some("s1")));
    let answer = w.last(&chat);
    assert_eq!((answer.text.as_str(), answer.activities[0].status), ("Olá!", TaskStatus::Done));
}

#[tokio::test]
async fn a_service_can_wait_for_the_whole_answer() {
    let mut w = world().await;
    let chat = w.chat().await;
    let asked = tokio::spawn(w.hub.ask(AskChat { chat, text: "resuma".into() }));
    let ai = w.ais.recv().await.unwrap();
    ai.end("Resumo.", false);
    assert_eq!(asked.await.unwrap().unwrap().text, "Resumo.");
}

#[tokio::test]
async fn a_permission_waits_for_the_person_and_always_covers_the_next() {
    let mut w = world().await;
    let chat = w.chat().await;
    let ai = w.send(&chat, "rode os testes").await;
    let ask = |command: &str| {
        let (reply, answer) = oneshot::channel::<Answer>();
        ai.say.send(Signal::Ask(Ask { command: command.into(), ..Default::default() }, reply)).unwrap();
        answer
    };
    let answer = ask("npm test");
    let asked = w.until(|e| if let Event::Permission(p) = e { Some(p) } else { None }).await;
    assert_eq!(asked.status, PermissionStatus::Pending);
    w.hub.ask(AnswerPermission { id: asked.id.clone(), decision: Decision::Always }).await.unwrap();
    assert!(answer.await.unwrap().allow);
    assert!(ask("npm run build").await.unwrap().allow);
    assert!(w.hub.ask(AnswerPermission { id: asked.id, decision: Decision::Once }).await.is_err());

    // Parar nega o que ainda espera e termina como interrompida, não como erro.
    let waiting = ask("git push");
    w.until(|e| matches!(e, Event::Permission(p) if p.command == "git push").then_some(())).await;
    let mut ai = ai;
    w.hub.ask(StopChat(chat.clone())).await.unwrap();
    assert!(!waiting.await.unwrap().allow);
    assert!(matches!(ai.orders.recv().await, Some(Order::Stop)));
    ai.say.send(Signal::Exited).unwrap();
    assert_eq!(w.ended().await, TurnStatus::Cancelled);
    assert_eq!(w.last(&chat).error, None);
}

#[tokio::test]
async fn a_following_process_takes_the_next_message() {
    let mut w = world().await;
    let chat = w.chat().await;
    let mut ai = w.send(&chat, "suba o servidor").await;
    let server = Activity {
        id: Some("srv".into()),
        task_id: Some("t".into()),
        background: true,
        status: TaskStatus::Running,
        ..Default::default()
    };
    ai.say.send(Signal::Activity(server.clone())).unwrap();
    ai.say.send(Signal::Tasks(vec![BackgroundTask { task_id: "t".into(), label: String::new() }])).unwrap();
    ai.end("Subiu.", true);
    w.ended().await;
    assert!(w.hub.ask(Running).await.unwrap().is_empty());
    let first = w.last(&chat);
    assert!(!first.activities[0].detached);
    let waiting = w.hub.ask(FollowingChats).await.unwrap();
    assert_eq!((waiting[0].chat.as_str(), waiting[0].tasks.len()), (chat.as_str(), 1));
    w.hub.ask(StopTask { chat: chat.clone(), task: "t".into() }).await.unwrap();
    assert!(matches!(ai.orders.recv().await, Some(Order::StopTask(id)) if id == "t"));

    w.hub.ask(message(&chat, "e agora?")).await.unwrap();
    assert!(matches!(ai.orders.recv().await, Some(Order::Say(prompt)) if prompt.text == "e agora?"));
    // A novidade da tarefa vai para a resposta que a começou.
    ai.say.send(Signal::Activity(Activity { status: TaskStatus::Done, ..server })).unwrap();
    let owner = w.until(|e| if let Event::Activity { message, .. } = e { Some(message) } else { None }).await;
    assert_eq!(owner, first.id);
    ai.end("Pronto.", false);
    ai.say.send(Signal::Exited).unwrap();
    w.ended().await;
    assert_eq!(w.last(&chat).text, "Pronto.");
    assert!(w.hub.ask(FollowingChats).await.unwrap().is_empty());
}

#[tokio::test]
async fn another_ai_gets_the_history_until_it_answers() {
    let mut w = world().await;
    let chat = w.chat().await;
    let ai = w.send(&chat, "a senha é azul").await;
    ai.end("Anotado.", false);
    ai.say.send(Signal::Exited).unwrap();
    w.ended().await;

    w.hub.ask(SwitchProvider { chat: chat.clone(), provider: Provider::Codex }).await.unwrap();
    let ai = w.send(&chat, "qual é a senha?").await;
    assert_eq!((ai.turn.provider, &ai.turn.session), (Provider::Codex, &None));
    assert!(
        ai.turn.prompt.before.contains("<historico>") && ai.turn.prompt.before.contains("a senha é azul")
    );
    assert!(ai.turn.prompt.text == "qual é a senha?");
    // A IA caiu: o histórico ainda precisa ir na próxima tentativa.
    drop(ai);
    assert_eq!(w.ended().await, TurnStatus::Error);
    assert!(w.hub.ask(GetChat(chat)).await.unwrap().handoff_pending);
}
