//! O serviço contra um ssh de mentira (`fixtures/fake-ssh.cjs`): os comandos rodam no Git Bash com o HOME numa pasta
//! temporária, a "VPS", e o executor de lá é o de verdade, com Node. Nada sai deste computador.

use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::{Map, Value, json};
use vesta_contract::{
    agents::*,
    ai::{Connection, Connections, Mode, Provider},
    places::*,
    project::{Project, Projects},
};
use vesta_hub::Hub;
use vesta_store::Store;

use crate::{Config, mount_with, ssh};

const FAKE_SSH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/fixtures/fake-ssh.cjs");
const ADDRESS: &str = "thiago@203.0.113.10";

fn node() -> PathBuf {
    let name = if cfg!(windows) { "node.exe" } else { "node" };
    std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
        .expect("os testes precisam do Node no PATH")
}

struct App {
    hub: Hub,
    store: Store,
    agents: Arc<Mutex<Vec<Agent>>>,
    dir: tempfile::TempDir,
}

/// O diário dos agents, só com o que os lugares pedem dele.
fn fake_services(hub: &Hub, agents: &Arc<Mutex<Vec<Agent>>>) {
    let list = agents.clone();
    hub.serve(move |_: Agents| {
        let all = list.lock().unwrap().clone();
        async move { Ok(all) }
    });
    let list = agents.clone();
    hub.serve(move |r: SetAgentPlace| {
        let mut all = list.lock().unwrap();
        let agent = all.iter_mut().find(|a| a.id == r.agent).unwrap();
        match r.install {
            Some(install) => drop(agent.places.insert(r.place, install)),
            None => drop(agent.places.shift_remove(&r.place)),
        }
        async { Ok(()) }
    });
    let list = agents.clone();
    hub.serve(move |r: ImportPlaceRun| {
        let mut all = list.lock().unwrap();
        all.iter_mut().find(|a| a.id == r.agent).unwrap().import_run(r.run, &r.place, 1);
        async { Ok(()) }
    });
    hub.serve(|_: Connections| async {
        let exe = Some("ia".into());
        Ok(vec![Connection { provider: Provider::Claude, exe, ..Default::default() }])
    });
    hub.serve(|_: Projects| async {
        Ok(vec![Project {
            id: "p1".into(),
            name: "Site".into(),
            path: "C:/site".into(),
            ..Default::default()
        }])
    });
}

fn agent(id: &str, name: &str) -> Agent {
    Agent {
        id: id.into(),
        name: name.into(),
        prompt: "Olhe o disco".into(),
        project_id: Some("p1".into()),
        mode: Mode::Read,
        check: false,
        ..Default::default()
    }
}

fn app() -> App {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for folder in ["vps/home", "vps/bin", "pc"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    // A "IA" da VPS só precisa existir para ser achada; a pasta deste PC nunca toca no Agendador.
    fs::write(root.join("vps/bin/claude"), "#!/bin/sh\n").unwrap();
    fs::write(root.join("pc/config.json"), r#"{"scheduler":"none"}"#).unwrap();
    let text = |p: PathBuf| p.to_string_lossy().replace('\\', "/");
    let ssh = ssh::Ssh {
        program: node(),
        args: vec![text(PathBuf::from(FAKE_SSH)), text(root.join("vps/home")), text(root.join("vps/bin"))],
    };
    let store = Store::open(&root.join("vesta.db")).unwrap();
    let hub = Hub::new(tokio::runtime::Handle::current());
    let agents = Arc::new(Mutex::new(vec![agent("a1", "Faxina"), agent("a2", "Logs")]));
    fake_services(&hub, &agents);
    let config = Config { pc_home: root.join("pc"), launcher: (node(), vec!["--vesta-agent".into()]), ssh };
    mount_with(&hub, &store, config).unwrap();
    App { hub, store, agents, dir }
}

impl App {
    fn agent(&self, id: &str) -> Agent {
        self.agents.lock().unwrap().iter().find(|a| a.id == id).unwrap().clone()
    }

    fn vps_file(&self, path: &str) -> PathBuf {
        self.dir.path().join("vps/home/.vesta-agents").join(path)
    }

    async fn place(&self, id: &str) -> PlaceView {
        self.hub.ask(Places).await.unwrap().into_iter().find(|p| p.id == id).unwrap()
    }

    /// A IA de lá vira um script que responde com uma lição.
    fn fake_ai(&self) {
        let script = self.dir.path().join("ia.cjs");
        let reply = json!({ "type": "result", "result": "Disco em ordem.\nLição: olhar o /var" });
        let code =
            format!("process.stdin.resume().on('end', () => console.log({}))", json!(reply.to_string()));
        fs::write(&script, code).unwrap();
        let file = self.vps_file("config.json");
        let mut config: Map<String, Value> = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        config.insert("ais".into(), json!({ "claude": { "exe": node(), "args": [script] } }));
        fs::write(file, serde_json::to_vec(&config).unwrap()).unwrap();
    }

    async fn connect(&self) -> String {
        let request = ConnectPlace { name: "Servidor".into(), host: ADDRESS.into(), port: 2222 };
        let connected = self.hub.ask(request).await.unwrap();
        connected.place.unwrap_or_else(|| panic!("não conectou: {:?}", connected.steps))
    }
}

#[test]
fn only_a_real_address_reaches_ssh_and_arguments_stay_one_word() {
    for bad in ["-oProxyCommand=calc", "-l@vps", "a b@host", "thiago@host;rm", "", "host:22", "u@-h", "a@b@c"]
    {
        assert!(Target::new(bad, 22).is_err(), "{bad}");
    }
    let target = Target::new(" thiago@203.0.113.10 ", 0).unwrap();
    assert_eq!((target.host.as_str(), target.port), (ADDRESS, 22));
    assert_eq!(Target::new("meu-vps", 2222).unwrap().ssh_line(), "ssh -p 2222 meu-vps");
    assert_eq!(ssh::quote("it's; $(rm)"), "'it'\\''s; $(rm)'");
    let changed = ssh::Output {
        code: Some(255),
        out: String::new(),
        err: "@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\nHost key verification failed.".into(),
    };
    assert!(changed.offline() && changed.error().contains("A chave do servidor mudou"));
}

#[tokio::test]
async fn ssh_never_asks_for_a_password_nor_takes_a_changed_key() {
    let dir = tempfile::tempdir().unwrap();
    let echo = dir.path().join("argv.cjs");
    fs::write(&echo, "console.log(JSON.stringify(process.argv.slice(2)))").unwrap();
    let ssh = ssh::Ssh { program: node(), args: vec![echo.to_string_lossy().into_owned()] };
    let target = Target::new("thiago@vps", 2222).unwrap();
    let output = ssh.sh(&target, "echo 'a b'", &[], Duration::from_secs(30)).await;
    let args: Vec<String> = serde_json::from_str(&output.out).unwrap();
    assert!(args.contains(&"BatchMode=yes".into()));
    assert!(args.contains(&"StrictHostKeyChecking=accept-new".into()));
    let tail = &args[args.len() - 4..];
    assert_eq!(tail, ["-p", "2222", "thiago@vps", "sh -lc 'echo '\\''a b'\\'''"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_gets_the_agent_runs_it_and_brings_the_run_back() {
    let app = app();
    let id = app.connect().await;
    let place = app.place(&id).await;
    assert_eq!((place.name.as_str(), place.scheduler.as_str(), place.online), ("Servidor", "none", true));
    assert!(place.ais.iter().any(|a| a.provider == Provider::Claude && a.installed));
    assert!(!place.runner_outdated && app.vps_file("runner/vesta-agent.cjs").is_file());
    app.fake_ai();

    let results = app.hub.ask(InstallAgents { place: id.clone(), agents: vec!["a1".into()] }).await.unwrap();
    assert_eq!(results, [("a1".to_owned(), None)]);
    let sent: Value =
        serde_json::from_slice(&fs::read(app.vps_file("agents/faxina/agent.json")).unwrap()).unwrap();
    // O projeto fica neste PC: lá não há pasta dele.
    assert_eq!((sent["projectName"].as_str(), &sent["cwd"]), (Some("Site"), &Value::Null));
    assert_eq!(app.agent("a1").places[&id]["slug"], "faxina");

    app.hub.ask(RunAtPlace { agent: "a1".into(), place: None }).await.unwrap();
    for _ in 0..100 {
        if !app.agent("a1").runs.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        app.hub.ask(RefreshPlace(id.clone())).await.unwrap();
    }
    let done = app.agent("a1");
    let run = done.runs.first().expect("a execução voltou");
    assert_eq!((run.status, run.place.as_deref()), (RunStatus::Ok, Some(id.as_str())), "{}", run.error);
    assert_eq!(done.lessons.first().map(|l| l.text.as_str()), Some("olhar o /var"));

    // Mudou no VeSTA: a próxima leitura leva sozinha.
    let before = app.agent("a1").places[&id]["hash"].clone();
    app.agents.lock().unwrap()[0].prompt = "Olhe a memória".into();
    app.hub.ask(RefreshPlace(id.clone())).await.unwrap();
    assert_ne!(app.agent("a1").places[&id]["hash"], before);
    assert!(!app.place(&id).await.agents[0].outdated);

    // Um turno de equipe: vai, roda solto e é lido de volta. Reler o lugar regravou a configuração de lá.
    app.fake_ai();
    let job = JobSpec { id: "j1".into(), prompt: "Oi".into(), folder: "t1/dev".into(), ..Default::default() };
    app.hub.ask(StartJob { place: id.clone(), job }).await.unwrap();
    let mut result = None;
    for _ in 0..100 {
        let jobs = app.hub.ask(PlaceJobs(id.clone())).await.unwrap();
        result = jobs.into_iter().find(|j| j.state == JobState::Done).and_then(|j| j.result);
        if result.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(result.unwrap().text.starts_with("Disco em ordem."));
    app.hub.ask(ClearJob { place: id.clone(), id: "j1".into() }).await.unwrap();
    assert!(app.hub.ask(PlaceJobs(id.clone())).await.unwrap().is_empty());

    // Fora do ar: a última lista fica, marcada.
    fs::write(app.dir.path().join("vps/vps-down"), "").unwrap();
    let error = app.hub.ask(PlaceJobs(id.clone())).await.unwrap_err().to_string();
    assert!(error.starts_with(OFFLINE) && error.contains("timed out"), "{error}");
    let place = app.place(&id).await;
    assert_eq!((place.online, place.agents.len()), (false, 1));
    fs::remove_file(app.dir.path().join("vps/vps-down")).unwrap();

    assert_eq!(app.hub.ask(ForgetPlace(id.clone())).await.unwrap(), 0);
    assert!(!app.agent("a1").installed_somewhere() && !app.vps_file("agents/faxina").exists());
    assert_eq!(app.hub.ask(Places).await.unwrap().len(), 1);
}

#[tokio::test]
async fn this_computer_installs_lists_and_removes_without_a_server() {
    let app = app();
    let install = InstallAgents { place: HERE.into(), agents: vec!["a2".into(), "sumiu".into()] };
    let results = app.hub.ask(install).await.unwrap();
    assert_eq!(results[0], ("a2".to_owned(), None));
    assert_eq!(results[1].1.as_deref(), Some("Agent não encontrado"));
    let pc = app.place(HERE).await;
    assert_eq!(
        (pc.agents.len(), pc.agents[0].agent.as_deref(), pc.agents[0].outdated),
        (1, Some("a2"), false)
    );
    app.hub.ask(RemoveInstall { agent: "a2".into(), place: None }).await.unwrap();
    assert!(!app.agent("a2").installed_somewhere() && app.place(HERE).await.agents.is_empty());
}

#[tokio::test]
async fn an_imported_server_keeps_what_this_version_does_not_know() {
    let app = app();
    let old = json!({ "id": "vps-1", "name": "Antiga", "host": ADDRESS, "port": 22, "home": "/h/.vesta-agents",
        "node": "/usr/bin/node", "scheduler": "systemd", "linger": null, "seen": null, "error": "", "novo": { "a": 1 },
        "runner": { "version": "0.40.0", "hash": "velho", "at": 1 }, "online": false,
        "snapshot": { "at": 5, "list": [{ "slug": "x", "vestaId": "fora", "name": "X", "provider": "claude",
            "running": null, "last": null, "task": "", "outro": true }] } });
    app.store.save_doc("places", "vps-1", &old).unwrap();
    app.store.save_record("placesAuto", &false).unwrap();
    let place = app.place("vps-1").await;
    assert_eq!((place.online, place.auto, place.runner_outdated), (false, false, true));
    assert_eq!((place.agents[0].listed.slug.as_str(), place.agents[0].agent.as_ref()), ("x", None));
    let brief = app.hub.ask(PlaceBriefs).await.unwrap().remove(0);
    assert!(!brief.runner_ready && !brief.online);
    let saved: Value = app.store.doc("places", "vps-1").unwrap().unwrap();
    assert_eq!((&saved["novo"]["a"], &saved["snapshot"]["list"][0]["outro"]), (&json!(1), &json!(true)));
}
