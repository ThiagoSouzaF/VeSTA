//! O serviço contra skills, conversas e IA de mentira.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use serde_json::json;
use vesta_contract::{
    Event,
    agents::Agents,
    ai::{AskAi, Connection, Connections, Mode, Provider},
    chat::*,
    memory::{Notes, RunStatus, Schedule},
    new_id, now,
    refine::*,
    skills::*,
};

use super::*;
use crate::prompts;

const NEW_TEXT: &str = "---\nname: x\ndescription: Faz X. Use quando pedir commit.\n---\nEm português.";

/// Uma skill `/x`, o que foi pedido à IA e as mensagens mandadas.
struct World {
    meta: SkillMeta,
    proposal: Option<(String, ProposalMeta)>,
    sent: Vec<(String, String)>,
    asked: Vec<(ChatHead, String)>,
}

struct App {
    hub: Hub,
    store: Store,
    world: Arc<Mutex<World>>,
    broken: Arc<AtomicBool>,
    dir: tempfile::TempDir,
}

fn skill_services(hub: &Hub, world: &Arc<Mutex<World>>) {
    let w = world.clone();
    hub.serve(move |_: Skills| {
        let world = w.lock().unwrap();
        let mut meta = world.meta.clone();
        meta.proposal = world.proposal.as_ref().map(|p| serde_json::to_value(&p.1).unwrap());
        async move { Ok(SkillsOverview { skills: vec![meta], drafts: Vec::new() }) }
    });
    let w = world.clone();
    hub.serve(move |ReadSkill(name)| {
        let meta = w.lock().unwrap().meta.clone();
        async move {
            anyhow::ensure!(name == meta.name, "Skill não encontrada: {name}");
            Ok(SkillDetail { meta, text: "texto em uso".into(), ..Default::default() })
        }
    });
    let w = world.clone();
    hub.serve(move |p: ProposeSkill| {
        w.lock().unwrap().proposal = Some((p.text, p.meta));
        async { Ok(Vec::new()) }
    });
    let w = world.clone();
    hub.serve(move |_: ReadSkillProposal| {
        let found = w.lock().unwrap().proposal.clone().map(|(text, meta)| SkillProposalFiles {
            meta,
            text,
            current: "texto em uso".into(),
            description: "Faz X. Use quando pedir commit.".into(),
            current_description: "Faz X.".into(),
            body: "CORPO NOVO".into(),
            current_body: "CORPO ATUAL".into(),
        });
        async move { Ok(found) }
    });
    let w = world.clone();
    hub.serve(move |r: SetSkillTrial| {
        if let Some((_, meta)) = &mut w.lock().unwrap().proposal
            && meta.at == r.at
        {
            meta.test = Some(r.trial);
        }
        async { Ok(()) }
    });
    let w = world.clone();
    hub.serve(move |_: MarkSkillReviewed| {
        w.lock().unwrap().meta.reviewed_at = now();
        async { Ok(()) }
    });
}

fn chat_services(hub: &Hub, store: &Store, world: &Arc<Mutex<World>>, broken: &Arc<AtomicBool>) {
    let s = store.clone();
    hub.serve(move |_: Chats| {
        let chats = s.chats();
        async move { chats }
    });
    let s = store.clone();
    hub.serve(move |new: CreateChat| {
        let chat = ChatHead {
            id: new_id(),
            title: new.title,
            provider: new.provider,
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
    hub.serve(move |DeleteChat(id)| {
        let done = s.delete_chat(&id);
        async move { done }
    });
    let s = store.clone();
    hub.serve(move |m: Messages| {
        let page = s.messages(&m.chat, m.before, m.limit);
        async move { page }
    });
    let (w, broken) = (world.clone(), broken.clone());
    hub.serve(move |m: SendMessage| {
        w.lock().unwrap().sent.push((m.chat, m.text));
        let fail = broken.load(Ordering::SeqCst);
        async move {
            anyhow::ensure!(!fail, "sem IA");
            Ok(())
        }
    });
    // A IA da revisão: propõe pela ferramenta e responde.
    let (s, w, inner) = (store.clone(), world.clone(), hub.clone());
    hub.serve(move |ask: AskChat| {
        let (store, world, hub) = (s.clone(), w.clone(), inner.clone());
        async move {
            world.lock().unwrap().asked.push((store.chat(&ask.chat)?, ask.text));
            let args = json!({ "texto": NEW_TEXT, "mudancas": ["Pede português"] });
            hub.ask(ProposeRefine { chat: ask.chat, args }).await?;
            Ok(Arc::new(Message { role: Role::Assistant, text: "ok".into(), ..Default::default() }))
        }
    });
}

/// A IA dos testes: a resposta repete a versão que seguiu, e o juiz prefere a nova.
fn answer(prompt: &str) -> String {
    if prompt.contains("Você prepara um teste") {
        return r#"```json
{"gatilhos":[{"pedido":"faça um commit","deve":true},{"pedido":"oi","deve":false}]}
```"#
            .into();
    }
    if prompt.contains("juiz imparcial") {
        let verdicts: Vec<_> = prompt
            .split("### Resposta A\n")
            .skip(1)
            .enumerate()
            .map(|(i, a)| {
                let winner = if a.starts_with("CORPO NOVO") { "A" } else { "B" };
                json!({ "pedido": i + 1, "vencedor": winner })
            })
            .collect();
        return json!(verdicts).to_string();
    }
    if prompt.contains("## Skills disponíveis") {
        let found = if prompt.contains("pedir commit") { r#""x""# } else { "null" };
        return format!(r#"[{{"pedido":1,"skill":{found}}},{{"pedido":2,"skill":null}}]"#);
    }
    if prompt.contains("CORPO NOVO") { "CORPO NOVO".into() } else { "CORPO ATUAL".into() }
}

fn app_with(prepare: impl FnOnce(&Store)) -> App {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("vesta.db")).unwrap();
    // O pedido, a resposta e a correção de um uso de `/x`.
    let used = ChatHead { id: "uso".into(), title: "Commit".into(), ..Default::default() };
    store.save_chat(&used).unwrap();
    // A correção vem um minuto depois.
    for (role, text, created_at) in [
        (Role::User, "faça o commit", 90),
        (Role::Assistant, "done", 100),
        (Role::User, "Não, em português", 60_100),
    ] {
        let message = Message { id: new_id(), role, text: text.into(), created_at, ..Default::default() };
        store.save_message("uso", &message).unwrap();
    }
    prepare(&store);
    let meta = SkillMeta {
        name: "x".into(),
        enabled: true,
        recent: vec![Recent { chat_id: "uso".into(), at: 100 }],
        ..Default::default()
    };
    let world = Arc::new(Mutex::new(World { meta, proposal: None, sent: Vec::new(), asked: Vec::new() }));
    let broken = Arc::new(AtomicBool::new(false));
    let hub = Hub::new(tokio::runtime::Handle::current());
    skill_services(&hub, &world);
    chat_services(&hub, &store, &world, &broken);
    hub.serve(|_: Agents| async { Ok(Vec::new()) });
    hub.serve(|_: Notes| async { Ok(Vec::new()) });
    hub.serve(|_: Connections| async {
        Ok(vec![Connection { provider: Provider::Codex, exe: Some("codex".into()), ..Default::default() }])
    });
    let replaced = world.clone();
    hub.serve(move |ask: AskAi| {
        // Uma proposta nova chega no meio do teste de quem pediu "troque".
        if ask.model == "troque" {
            let proposal = ProposalMeta { at: 2, ..Default::default() };
            replaced.lock().unwrap().proposal = Some((NEW_TEXT.into(), proposal));
        }
        async move { Ok(answer(&ask.prompt)) }
    });
    mount(&hub, &store, dir.path()).unwrap();
    App { hub, store, world, broken, dir }
}

impl App {
    async fn until<T>(&self, mut found: impl FnMut() -> Option<T>) -> T {
        for _ in 0..200 {
            if let Some(value) = found() {
                return value;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("não chegou lá");
    }

    fn start(&self, goal: &str) -> StartRefine {
        StartRefine { target: Target::skill("x"), provider: None, model: String::new(), goal: goal.into() }
    }

    async fn run_ended(&self) -> AutoRun {
        for _ in 0..200 {
            let auto = self.hub.ask(RefineAutoStatus).await.unwrap();
            if let Some(run) = auto.runs.into_iter().find(|r| r.status != RunStatus::Running) {
                return run;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("a revisão não terminou");
    }
}

#[tokio::test]
async fn one_chat_per_target_gets_the_evidence_and_keeps_what_the_ai_proposes() {
    let app = app_with(|_| {});
    let chat = app.hub.ask(app.start("")).await.unwrap();
    assert_eq!(app.hub.ask(app.start("mais curta")).await.unwrap(), chat);
    let head = app.store.chat(&chat).unwrap();
    assert_eq!((head.mode, head.provider, head.memory), (Mode::Read, Provider::Codex, true));
    assert_eq!(head.extra["refine"], json!({ "kind": "skill", "name": "x" }));
    let sent: Vec<String> = app.world.lock().unwrap().sent.iter().map(|s| s.1.clone()).collect();
    assert_eq!(sent, ["Analise a skill x e proponha melhorias.", "mais curta"]);

    let brief = app.hub.ask(RefineBrief { chat: chat.clone() }).await.unwrap().unwrap();
    for part in ["texto em uso", "faça o commit", "(correção): Não, em português", "vesta_refine_propose"]
    {
        assert!(brief.contains(part), "falta {part}");
    }
    assert_eq!(app.hub.ask(RefineBrief { chat: "uso".into() }).await.unwrap(), None);

    let args = json!({ "texto": NEW_TEXT, "mudancas": [" Pede  português "], "testes": [{ "pedido": "t" }] });
    app.hub.ask(ProposeRefine { chat: chat.clone(), args }).await.unwrap();
    let proposal = app.hub.ask(GetProposal(Target::skill("x"))).await.unwrap().unwrap();
    assert_eq!((proposal.meta.chat_id.as_deref(), proposal.meta.from.as_str()), (Some(&*chat), "chat"));
    assert_eq!((proposal.meta.changes, proposal.meta.tests.len()), (vec!["Pede português".to_owned()], 1));
    assert!(app.hub.ask(ProposeRefine { chat, args: json!({ "texto": NEW_TEXT }) }).await.is_err());

    // Se o turno nem começa, o chat novo não fica para trás.
    app.store.delete_chat(&head.id).unwrap();
    app.broken.store(true, Ordering::SeqCst);
    assert!(app.hub.ask(app.start("")).await.is_err());
    assert_eq!(app.store.chats().unwrap().len(), 1);
    drop(app.dir);
}

#[tokio::test]
async fn the_review_runs_in_a_hidden_chat_and_the_same_signals_do_not_come_back() {
    let app = app_with(|_| {});
    let mut events = app.hub.listen();
    let found = app.hub.ask(RefineCandidates).await.unwrap();
    assert_eq!((found[0].label.as_str(), found[0].signals.corrections, found[0].weight), ("/x", 1, 11));

    let codex = SetRefineAuto { provider: Some(Provider::Codex), ..Default::default() };
    app.hub.ask(codex).await.unwrap();
    while events.try_recv().is_ok() {}
    app.hub.ask(RunRefineAuto).await.unwrap();
    let run = app.run_ended().await;
    assert_eq!((run.status, run.reviewed, run.proposed), (RunStatus::Ok, 1, 1), "{}", run.error);
    assert!(events.try_recv().is_ok_and(|e| matches!(e, Event::Changed(_))));
    {
        let world = app.world.lock().unwrap();
        let (chat, text) = &world.asked[0];
        assert!(text.contains("Não faça perguntas"));
        assert_eq!((chat.memory, chat.extra["refineRun"].as_bool()), (false, Some(true)));
        assert!(!chat.is_listed());
        let meta = &world.proposal.as_ref().unwrap().1;
        assert_eq!((meta.from.as_str(), meta.chat_id.as_deref()), ("auto", None));
    }
    assert_eq!(app.store.chats().unwrap().len(), 1, "o chat escondido some");
    app.world.lock().unwrap().proposal = None;
    assert!(app.hub.ask(RefineCandidates).await.unwrap().is_empty());
    assert!(app.hub.ask(RunRefineAuto).await.unwrap_err().to_string().contains("Nada para revisar"));
}

#[tokio::test]
async fn a_due_schedule_runs_on_opening_and_an_interrupted_review_is_closed() {
    let app = app_with(|store| {
        let old = AutoRun { id: "velha".into(), status: RunStatus::Running, ..Default::default() };
        let auto = RefineAuto {
            enabled: true,
            provider: Provider::Codex,
            next_run_at: Some(1),
            runs: vec![old],
            ..Default::default()
        };
        store.save_record("refineAuto", &auto).unwrap();
    });
    let auto = app
        .until(|| {
            let auto: RefineAuto = app.store.record("refineAuto").unwrap().unwrap();
            (auto.runs.len() == 2 && auto.runs[0].status == RunStatus::Ok).then_some(auto)
        })
        .await;
    assert_eq!((auto.runs[0].trigger.as_str(), auto.runs[1].status), ("schedule", RunStatus::Error));
    assert!(auto.next_run_at.unwrap() > now());

    let schedule = Schedule { time: "11:00".into(), ..Default::default() };
    let change = SetRefineAuto { schedule: Some(schedule), per_run: Some(4), ..Default::default() };
    let auto = app.hub.ask(change).await.unwrap();
    assert_eq!((auto.per_run, auto.schedule.time.as_str()), (3, "11:00"), "4 não é um limite válido");
    let off = SetRefineAuto { enabled: Some(false), ..Default::default() };
    assert_eq!(app.hub.ask(off).await.unwrap().next_run_at, None);
}

#[tokio::test]
async fn a_test_compares_both_versions_and_checks_the_description() {
    let app = app_with(|_| {});
    let tests = ["um", "dois"].map(|p| TestCase { pedido: p.into(), esperado: String::new() });
    let meta = ProposalMeta { at: 1, tests: tests.into(), ..Default::default() };
    app.world.lock().unwrap().proposal = Some((NEW_TEXT.into(), meta));
    let test = |model: &str| TestProposal { name: "x".into(), provider: None, model: model.into() };
    app.hub.ask(test("")).await.unwrap();
    let trial = app
        .until(|| {
            let world = app.world.lock().unwrap();
            let trial = world.proposal.as_ref().unwrap().1.test.clone().unwrap();
            (trial.status != TrialStatus::Running).then_some(trial)
        })
        .await;
    assert_eq!(trial.status, TrialStatus::Done, "{}", trial.error);
    assert_eq!(trial.wins, Wins { proposta: 2, atual: 0, empate: 0 });
    let triggers = trial.triggers.unwrap();
    assert_eq!((triggers.total, triggers.atual, triggers.proposta, triggers.same), (2, 1, 2, false));

    // Trocada no meio do teste, a proposta nova não recebe o resultado da velha.
    app.hub.ask(test("troque")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let world = app.world.lock().unwrap();
    assert_eq!(world.proposal.as_ref().unwrap().1.test, None);
}

#[test]
fn replies_are_read_even_with_text_around_and_the_judge_is_not_told_which_is_which() {
    let block = prompts::parse_json("Aqui:\n```json\n{\"a\":1}\n```").unwrap();
    assert_eq!(block, json!({ "a": 1 }));
    assert_eq!(prompts::parse_json("veja [{\"a\":1},{\"a\":2}] fim").unwrap()[1]["a"], 2);
    assert_eq!(prompts::parse_json("nada aqui"), None);
    let cases = [TestCase { pedido: "p".into(), ..Default::default() }];
    let asked = prompts::judge(&cases, &[("antiga".into(), "nova".into())], &[true]);
    assert!(asked.contains("### Resposta A\nnova") && !asked.contains("proposta"));
    let judged = prompts::read_judge(r#"[{"pedido":1,"vencedor":"a"}]"#, &cases, &[true]);
    assert_eq!(judged[0].winner, Winner::Proposta);
}
