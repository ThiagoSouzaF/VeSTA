use std::path::Path;

use vesta_contract::{ai::Provider, chat::ChatHead, systems::*};

use super::*;
use crate::{disk, systems::runtime::judge_for};

/// Uma pasta de skills: (nome, corpo).
fn folder(dir: &Path, skills: &[(&str, &str)]) {
    for (name, body) in skills {
        write(&dir.join(name).join("SKILL.md"), &skill(name, &format!("{name} faz algo"), body));
    }
}

/// Um checkout git lido dos arquivos.
fn fake_git(dir: &Path) {
    write(&dir.join(".git/HEAD"), "ref: refs/heads/main\n");
    write(&dir.join(".git/packed-refs"), &format!("{} refs/heads/main\n", "a".repeat(40)));
    write(&dir.join(".git/config"), "[remote \"origin\"]\n\turl = https://github.com/dono/sistema.git\n");
}

async fn scan(w: &World, input: SystemInput) -> SystemPreview {
    w.hub.ask(ScanSystem(input)).await.unwrap()
}

fn install(preview: &SystemPreview, trust: Option<String>) -> InstallSystem {
    InstallSystem {
        scan: preview.scan.clone(),
        name: String::new(),
        entry: String::new(),
        trust,
        replace: false,
    }
}

#[tokio::test]
async fn a_folder_with_scripts_needs_trust_in_exactly_what_was_read() {
    let w = world_with(FakeNet::default(), |dir| {
        let repo = dir.join("repo");
        fake_git(&repo);
        folder(&repo.join("skills"), &[("kit", "Use /kit-plan."), ("kit-plan", "")]);
        write(&repo.join("skills/kit/scripts/run.mjs"), "x");
    });
    let preview = scan(&w, SystemInput::Folder(w.path("repo").to_string_lossy().into())).await;
    assert_eq!((preview.name.as_str(), preview.entry.as_str(), preview.tools), ("kit", "kit", true));
    assert_eq!(
        (preview.origin.label.as_str(), preview.origin.commit.clone()),
        ("dono/sistema", "a".repeat(40))
    );
    assert!(w.hub.ask(install(&preview, None)).await.unwrap_err().to_string().contains("confia"));
    assert!(w.hub.ask(install(&preview, Some("outro".into()))).await.is_err());
    let meta = w.hub.ask(install(&preview, Some(preview.hash.clone()))).await.unwrap();
    assert_eq!(meta.trusted.unwrap().hash, Some(preview.hash.clone()));
    assert!(w.hub.ask(install(&preview, Some(preview.hash.clone()))).await.is_err(), "leitura usada");

    // Uma atualização mantém ligado ou desligado e os ajustes dos programas.
    let off = UpdateSystem { id: "kit".into(), enabled: Some(false), entry: Some("kit-plan".into()) };
    w.hub.ask(off).await.unwrap();
    write(&w.path("data/systems/kit/home/config.json"), "{}");
    let again = scan(&w, SystemInput::Folder(w.path("repo").to_string_lossy().into())).await;
    let mut request = install(&again, Some(again.hash.clone()));
    assert!(w.hub.ask(install(&again, Some(again.hash.clone()))).await.is_err(), "já existe");
    request.replace = true;
    assert!(!w.hub.ask(request).await.unwrap().enabled);
    assert!(w.path("data/systems/kit/home/config.json").is_file());
    let detail = w.hub.ask(ReadSystem("kit".into())).await.unwrap();
    assert!(detail.entry_text.contains("Use /kit-plan."));
    w.hub.ask(DeleteSystem("kit".into())).await.unwrap();
    assert!(w.hub.ask(Systems).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_github_link_is_pinned_to_the_commit_read() {
    let net = FakeNet(
        [
            ("skills/kit/SKILL.md", skill("kit", "K.", "x")),
            ("skills/kit/ref.md", "apoio".to_owned()),
            ("skills/kit-plan/SKILL.md", skill("kit-plan", "P.", "x")),
        ]
        .map(|(p, t)| (p.to_owned(), t))
        .into(),
    );
    let w = world_with(net, |_| {});
    let preview = scan(&w, SystemInput::Github("https://github.com/dono/kit".into())).await;
    let commit = "c".repeat(40);
    assert_eq!((preview.origin.commit.clone(), preview.origin.license.as_str()), (commit.clone(), "MIT"));
    assert!(preview.origin.url.contains(&format!("/tree/{commit}")));
    assert_eq!((preview.entry.as_str(), preview.tools), ("kit", false));
    w.hub.ask(install(&preview, None)).await.unwrap();
    assert_eq!(disk::read_text(&w.path("data/systems/kit/skills/kit/ref.md")).unwrap(), "apoio");
}

#[tokio::test]
async fn systems_are_found_among_the_ais_skills() {
    let w = world_with(FakeNet::default(), |dir| {
        let loose = dir.join("claude/skills");
        folder(&loose, &[("revisar", ""), ("revisar-ui", "/revisar"), ("revisar-api", ""), ("sozinha", "")]);
        let plugin = dir.join("claude/plugins/cache/m/kit/1/skills");
        folder(&plugin, &[("a", ""), ("b", "")]);
    });
    let found = w.hub.ask(FoundSystems).await.unwrap();
    let names: Vec<_> = found.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, ["revisar", "kit"]);
    assert_eq!(found[0].signals, ["prefixo", "citações"]);
    assert_eq!(found[0].skills.len(), 3, "a solta fica de fora");
    assert_eq!(found[1].signals, ["plugin"]);
    let preview = scan(&w, SystemInput::Found(found[0].key.clone())).await;
    assert_eq!(w.hub.ask(install(&preview, None)).await.unwrap().origin.kind, "native");
}

fn shipped(dir: &Path) {
    let at = dir.join("bundled/systems/100x");
    folder(&at.join("repo/skills"), &[("100x", "Use /100x-judge."), ("100x-judge", "")]);
    write(&at.join("repo/bin/100x.mjs"), "console.log(1)\n");
    let origin = serde_json::json!({"kind": "vesta", "label": "dono/100x", "commit": "c".repeat(40)});
    let manifest = serde_json::json!({"id": "100x", "version": 1, "name": "100x Engineer", "entry": "100x",
        "adapter": "100x", "tools": true, "origin": origin});
    write(&at.join("system.json"), &manifest.to_string());
}

#[tokio::test]
async fn a_shipped_system_in_a_chat_with_its_budget() {
    let w = world_with(FakeNet::default(), shipped);
    w.chat("c", Provider::Claude);
    let meta = w.hub.ask(Systems).await.unwrap().remove(0);
    assert_eq!((meta.entry.as_str(), meta.trusted.unwrap().by.as_deref()), ("100x", Some("vesta")));
    let sh = disk::read_text(&w.path("data/systems/.bin/100x/100x")).unwrap();
    assert!(sh.contains("exec \"node\"") && sh.contains("repo/bin/100x.mjs\" \"$@\""));
    assert!(
        disk::read_text(&w.path("data/systems/.bin/100x/vesta-judge.cmd"))
            .unwrap()
            .contains("\"--vesta-judge\" %*")
    );
    let config = disk::read_text(&w.path("data/systems/100x/home/config.json")).unwrap();
    assert!(config.contains("vesta-judge") && config.contains("\"off\""));

    let system_for = || w.hub.ask(SystemFor { chat: "c".into() });
    let spent = |tokens| w.hub.ask(SystemSpent { chat: "c".into(), tokens });
    assert!(system_for().await.unwrap().is_none());
    assert_eq!(spent(10).await.unwrap(), None);
    let budget = Budget { minutes: 30, tokens: 500_000 };
    let turn_on = || UseSystem { chat: "c".into(), system: Some(("100x".into(), budget)) };
    assert_eq!(w.hub.ask(turn_on()).await.unwrap().unwrap().started_at, 0);

    let context = system_for().await.unwrap().unwrap();
    for part in [
        "<sistema nome=\"100x Engineer\">",
        "dono/100x @ccccccc",
        "`100x` já está no PATH",
        "até 30 min e 500 mil tokens novos",
        "<skill-de-entrada nome=\"100x\">\n---\nname: 100x",
    ] {
        assert!(context.preamble.contains(part), "{part}");
    }
    let env = |name: &str| context.env.iter().find(|e| e.0 == name).map(|e| e.1.clone());
    assert!(
        env("PATH")
            .unwrap()
            .starts_with(&*w.path("data").join("systems").join(".bin").join("100x").to_string_lossy())
    );
    assert!(env("VESTA_JUDGE").unwrap().contains("codex"), "outra empresa julga");
    assert!(env("X100_HOME").is_some() && context.ms_left.unwrap() <= 30 * 60_000);

    assert_eq!(spent(499_999).await.unwrap(), None);
    assert_eq!(spent(1).await.unwrap(), Some(BudgetOver::Tokens));
    assert!(system_for().await.unwrap_err().to_string().contains("Aumente o orçamento"));
    w.hub.ask(turn_on()).await.unwrap();
    assert!(system_for().await.is_ok(), "a contagem recomeça");

    // Um programa mexido no disco não roda.
    write(&w.path("data/systems/100x/repo/bin/100x.mjs"), "outra coisa");
    let context = system_for().await.unwrap().unwrap();
    assert!(context.env.is_empty() && context.preamble.contains("não roda programas"));

    let off = UpdateSystem { id: "100x".into(), enabled: Some(false), entry: None };
    w.hub.ask(off).await.unwrap();
    assert!(system_for().await.unwrap().is_none());
    assert!(w.hub.ask(turn_on()).await.unwrap_err().to_string().contains("Ligue o sistema"));
    w.hub.ask(UseSystem { chat: "c".into(), system: None }).await.unwrap();
    assert_eq!(w.hub.ask(ChatSystemOf { chat: "c".into() }).await.unwrap(), None);
    w.hub.ask(DeleteSystem("100x".into())).await.unwrap();
    assert!(!w.path("data/systems/.bin/100x").exists());
    assert_eq!(w.store.record::<serde_json::Value>("bundledSystems").unwrap().unwrap()["100x"], -1);
}

#[test]
fn the_judge_is_another_vendor_or_a_lighter_model() {
    let chat = |provider, model: &str| ChatHead { provider, model: model.into(), ..Default::default() };
    let installed = |p| Connection { provider: p, exe: Some("x".into()), ..Default::default() };
    let both = [installed(Provider::Claude), installed(Provider::Codex)];
    assert_eq!(judge_for(&chat(Provider::Claude, ""), &both), Some((Provider::Codex, String::new())));
    assert_eq!(judge_for(&chat(Provider::Codex, ""), &both), Some((Provider::Claude, String::new())));
    let one = [installed(Provider::Claude)];
    let opus = judge_for(&chat(Provider::Claude, "claude-opus-5-5"), &one);
    assert_eq!(opus, Some((Provider::Claude, "claude-sonnet-5-5".into())));
    assert_eq!(judge_for(&chat(Provider::Drael, ""), &[installed(Provider::Drael)]), None);
}
