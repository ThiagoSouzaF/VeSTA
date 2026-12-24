//! O que fica em disco: as cenas e o git.

use std::{fs, path::Path};

use super::*;

#[tokio::test]
async fn scenes_are_checked_stored_and_replaced_by_a_preset() {
    let app = app();
    let id = app.create(input()).await.id;
    let scene = |html: &str| SaveTeamScene {
        team: id.clone(),
        html: html.into(),
        name: "Minha".into(),
        prompt: String::new(),
        provider: String::new(),
        model: String::new(),
    };
    let bad = app.hub.ask(scene("<script src=\"https://x.test/a.js\"></script>")).await.unwrap_err();
    assert!(bad.to_string().contains("rede"));
    app.hub.ask(scene("<canvas></canvas>")).await.unwrap();
    assert_eq!(app.hub.ask(TeamScene(id.clone())).await.unwrap().unwrap(), "<canvas></canvas>");
    let file = app.dir.path().join("dados/team-scenes").join(format!("{id}.html"));
    assert!(file.exists());
    let team = app.hub.ask(SetScenePreset { team: id.clone(), preset: "pixel".into() }).await.unwrap();
    assert_eq!(team.visual.unwrap().name, "Pixel art");
    assert!(!file.exists() && app.hub.ask(TeamScene(id)).await.unwrap().is_none());
}

async fn git(dir: &Path, args: &[&str]) -> String {
    let identity = ["-c", "user.name=t", "-c", "user.email=t@t"];
    let mut command = vesta_proc::command("git");
    let output = command.arg("-C").arg(dir).args(identity).args(args).output().await.unwrap();
    assert!(output.status.success(), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// Uma equipe num projeto com git, depois do primeiro turno: as pastas já existem.
async fn started_in_git() -> (App, std::path::PathBuf, Team) {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("projeto");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]).await;
    git(&repo, &["config", "user.name", "t"]).await;
    git(&repo, &["config", "user.email", "t@t"]).await;
    fs::write(repo.join("a.txt"), "um\n").unwrap();
    git(&repo, &["add", "."]).await;
    git(&repo, &["commit", "-q", "-m", "início"]).await;

    let mut app = app_in(dir);
    let id = app.create(input()).await.id;
    app.hub.ask(StartTeam(id)).await.unwrap();
    app.turn().await.done("ok", 0);
    let team = app.until(|t| !t.busy()).await;
    (app, repo, team)
}

#[tokio::test]
async fn who_leaves_loses_the_folder_unless_it_has_unsaved_work() {
    for dirty in [false, true] {
        let (app, _, team) = started_in_git().await;
        let own = std::path::PathBuf::from(team.member("dev").unwrap().workdir.clone().unwrap());
        if dirty {
            fs::write(own.join("b.txt"), "dois\n").unwrap();
        }
        let mut input = team.input();
        input.members.retain(|m| m.id != "dev");
        let team = app.hub.ask(SaveTeam { id: Some(team.id), input }).await.unwrap();
        assert_eq!(own.exists(), dirty);
        assert_eq!(team.messages.iter().any(|m| m.text.contains("mudanças sem commit")), dirty);
    }
}

#[tokio::test]
async fn each_editor_has_a_worktree_and_a_merge_with_conflict_changes_nothing() {
    let (app, repo, team) = started_in_git().await;
    let id = team.id.clone();
    assert!(team.member("lider").unwrap().branch.is_none(), "quem só lê não ganha cópia");
    let dev = team.member("dev").unwrap().clone();
    assert_eq!(dev.branch.as_deref(), Some("equipe/time-do-site/dev"));
    let own = std::path::PathBuf::from(dev.workdir.unwrap());
    assert!(own.starts_with(app.dir.path().join("dados")));

    let merge = || MergeBranch { team: id.clone(), member: "dev".into() };
    fs::write(own.join("b.txt"), "dois\n").unwrap();
    assert!(app.hub.ask(merge()).await.unwrap_err().to_string().contains("pasta do agent"));
    git(&own, &["add", "."]).await;
    git(&own, &["commit", "-q", "-m", "b"]).await;
    assert_eq!(app.hub.ask(TeamBranches(id.clone())).await.unwrap()["dev"], 1);
    assert_eq!(app.hub.ask(merge()).await.unwrap().into, "main");
    assert!(repo.join("b.txt").exists());

    fs::write(own.join("a.txt"), "dev\n").unwrap();
    git(&own, &["commit", "-q", "-am", "dev"]).await;
    fs::write(repo.join("a.txt"), "main\n").unwrap();
    git(&repo, &["commit", "-q", "-am", "main"]).await;
    assert!(app.hub.ask(merge()).await.unwrap_err().to_string().contains("sem conflito"));
    assert_eq!(fs::read_to_string(repo.join("a.txt")).unwrap().trim(), "main");
    assert_eq!(git(&repo, &["status", "--porcelain"]).await, "");

    app.hub.ask(DeleteTeam(id)).await.unwrap();
    assert!(!own.exists());
    assert!(git(&repo, &["branch", "--list", "equipe/*"]).await.contains("dev"), "a branch fica");
}
