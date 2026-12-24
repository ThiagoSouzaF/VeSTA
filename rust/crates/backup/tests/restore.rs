//! Backup e restauração de ponta a ponta, pelos pedidos do contrato.

mod common;

use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use common::{App, app};
use serde_json::{Value, json};
use vesta_backup::apply_pending;
use vesta_contract::{
    backup::*,
    chat::{ChatHead, Message},
};
use vesta_store::Store;
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const PASSWORD: &str = "senha-de-teste-123";

fn filled() -> (App, rusqlite::Connection) {
    let app = app();
    let project = json!({ "id": "p1", "name": "Café Ação" });
    app.store.save_doc("projects", "p1", &project).unwrap();
    let chat = ChatHead {
        id: "c1".into(),
        title: "Plano do café".into(),
        project_id: Some("p1".into()),
        created_at: 1_793_000_000_000,
        ..ChatHead::default()
    };
    app.store.save_chat(&chat).unwrap();
    for n in 0..450 {
        let message = Message { id: format!("m{n}"), text: format!("fala {n}."), ..Message::default() };
        app.store.save_message("c1", &message).unwrap();
    }
    app.store.save_record("remote", &json!({ "token": "PAREAMENTO-SECRETO" })).unwrap();
    app.write("attachments/c1/menu.txt", "três itens");
    app.write("attachments/_staging/rascunho.txt", "x");
    app.write("skills/revisar/SKILL.md", "Revise.");
    app.write("systems/cem/sistema.json", "{}");
    app.write("team-scenes/t1.html", "<p>cena</p>");
    app.write("memory/wiki/ws/_meta.md", "---\nworkspace: vesta\n---\n");
    app.write("memory/wiki/ws/sc/_meta.md", "---\nproject: p1\n---\n");
    app.write("memory/wiki/ws/sc/decisions/porta.md", "Usar 8080.");
    app.write("memory/vesta-server.json", "{\"token\":\"TOKEN-LOCAL\"}");
    let db = rusqlite::Connection::open(app.data.path().join("memory/memory.db")).unwrap();
    db.execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE t (x); INSERT INTO t VALUES (7);").unwrap();
    // Devolvido aberto: a cópia precisa sair certa com o banco em uso.
    (app, db)
}

fn entries(file: &Path) -> Vec<(String, Vec<u8>)> {
    let mut zip = ZipArchive::new(File::open(file).unwrap()).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut entry = zip.by_index(i).unwrap();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            (entry.name().to_owned(), bytes)
        })
        .collect()
}

async fn backup(app: &App) -> PathBuf {
    app.hub.ask(BackupNow).await.unwrap().last.last_file.into()
}

async fn restore(app: &App, file: &Path, password: Option<&str>) -> Restore {
    let password = password.map(str::to_owned);
    app.hub.ask(RestoreBackup { file: file.into(), password }).await.unwrap()
}

/// Outro computador, com dados próprios que a restauração não pode perder.
fn other() -> App {
    let app = app();
    app.store.save_record("remote", &json!("meu-celular")).unwrap();
    app.store.save_record("uso", &json!("de antes")).unwrap();
    app.write("attachments/velho/a.txt", "a");
    app.write("skills/velha/SKILL.md", "v");
    app.write("memory/vesta-server.json", "daqui");
    app
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else if !entry.file_name().to_string_lossy().ends_with("-shm") {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// O app fechado e aberto de novo: a pasta de dados como ficou no disco, sem ninguém segurando o banco.
fn restart(app: &App) -> (tempfile::TempDir, Store) {
    let data = tempfile::tempdir().unwrap();
    copy(app.data.path(), data.path());
    assert!(apply_pending(data.path()).unwrap());
    assert!(!apply_pending(data.path()).unwrap(), "nada mais pendente");
    let store = Store::open(&data.path().join("vesta.db")).unwrap();
    (data, store)
}

#[tokio::test]
async fn the_zip_is_readable_and_leaves_this_computer_secrets_behind() {
    let (app, _memory) = filled();
    let files = entries(&backup(&app).await);
    let text = |name: &str| {
        let found = files.iter().find(|(n, _)| n == name);
        let names: Vec<_> = files.iter().map(|(n, _)| n).collect();
        String::from_utf8_lossy(&found.unwrap_or_else(|| panic!("falta {name} em {names:?}")).1).into_owned()
    };
    let chat = text("conversas/cafe-acao/2026-10-26-plano-do-cafe.md");
    assert!(chat.starts_with("# Plano do café"));
    let order = [0, 249, 250, 449].map(|n| chat.find(&format!("fala {n}.")).unwrap());
    assert!(order.is_sorted(), "todas as páginas, da mais antiga para a mais nova");
    assert_eq!(text("memoria-ia/cafe-acao/decisions/porta.md"), "Usar 8080.");
    assert!(text("LEIA-ME.md").contains("1 conversas"));
    for name in ["restaurar/vesta.db", "restaurar/memoria/memory.db", "restaurar/sistemas/cem/sistema.json"] {
        text(name);
    }
    for (name, bytes) in &files {
        assert!(!name.contains("_staging") && !name.contains("vesta-server"), "{name}");
        let content = String::from_utf8_lossy(bytes);
        assert!(!content.contains("PAREAMENTO-SECRETO") && !content.contains("TOKEN-LOCAL"), "{name}");
    }
}

async fn round_trip(password: Option<&str>) {
    let (source, _memory) = filled();
    if let Some(password) = password {
        assert!(source.hub.ask(SetBackupPassword(password.into())).await.unwrap().protected);
        assert!(!source.read("backup-senha.dpapi").contains(password));
    }
    let file = backup(&source).await;
    assert_eq!(file.extension().unwrap(), if password.is_some() { "vesta" } else { "zip" });

    let target = other();
    let folder = target.data.path().join("meus");
    let config = BackupConfig { folder: folder.display().to_string(), ..BackupConfig::default() };
    target.hub.ask(SaveBackupConfig(config)).await.unwrap();
    if password.is_some() {
        assert_eq!(restore(&target, &file, None).await, Restore::NeedsPassword { wrong: false });
        assert_eq!(
            restore(&target, &file, Some("outra-senha")).await,
            Restore::NeedsPassword { wrong: true }
        );
        assert!(!target.data.path().join("restore-pending").exists());
    }
    let Restore::Staged { manifest, warnings } = restore(&target, &file, password).await else {
        panic!("não preparou")
    };
    assert_eq!((manifest.counts.chats, manifest.counts.skills, warnings.len()), (1, 1, 0));
    assert_eq!(target.hub.ask(ListBackups).await.unwrap().len(), 1, "cópia de segurança antes de trocar");
    assert_eq!(target.store.chats().unwrap().len(), 0, "nada muda antes de reiniciar");

    let (data, store) = restart(&target);
    assert_eq!(store.chats().unwrap()[0].id, "c1");
    assert_eq!(store.messages("c1", None, 1000).unwrap().messages.len(), 450);
    assert_eq!(store.record::<Value>("remote").unwrap(), Some(json!("meu-celular")));
    let record: Value = store.record("backup").unwrap().unwrap();
    assert_eq!(record["folder"], folder.display().to_string());
    assert_eq!(record["lastRestore"]["errors"], json!([]));
    let before = Store::open(&data.path().join("vesta.antes-de-restaurar.db")).unwrap();
    assert_eq!(before.record::<Value>("uso").unwrap(), Some(json!("de antes")));
    for file in [
        "attachments/c1/menu.txt",
        "attachments.antes-de-restaurar/velho/a.txt",
        "skills/revisar/SKILL.md",
        "skills.antes-de-restaurar/velha/SKILL.md",
        "systems/cem/sistema.json",
        "team-scenes/t1.html",
        "memory/wiki/ws/sc/decisions/porta.md",
    ] {
        assert!(data.path().join(file).exists(), "{file}");
    }
    assert_eq!(std::fs::read_to_string(data.path().join("memory/vesta-server.json")).unwrap(), "daqui");
    let memory = rusqlite::Connection::open(data.path().join("memory/memory.db")).unwrap();
    assert_eq!(memory.query_row("SELECT x FROM t", [], |r| r.get::<_, i64>(0)).unwrap(), 7);
}

#[tokio::test]
async fn round_trip_without_password() {
    round_trip(None).await;
}

#[tokio::test]
async fn round_trip_with_password() {
    round_trip(Some(PASSWORD)).await;
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

async fn electron(name: &str, password: Option<&str>) {
    let target = other();
    if password.is_some() {
        let ask = InspectBackup { file: fixture(name), password: Some("senha-errada".into()) };
        assert_eq!(target.hub.ask(ask).await.unwrap(), Inspection::NeedsPassword { wrong: true });
    }
    let Restore::Staged { warnings, .. } = restore(&target, &fixture(name), password).await else { panic!() };
    assert_eq!(warnings, Vec::<String>::new());
    let (data, store) = restart(&target);
    assert_eq!(store.chats().unwrap()[0].title, "Plano do café");
    assert_eq!(store.messages("c1", None, 10).unwrap().messages[0].text, "Como fica o cardápio?");
    assert_eq!(store.record::<Value>("remote").unwrap(), Some(json!("meu-celular")));
    let read = |file: &str| std::fs::read_to_string(data.path().join(file)).unwrap();
    assert_eq!(read("attachments/c1/menu.txt"), "três itens");
    assert_eq!(read("skills/revisar/SKILL.md"), "Revise.");
    assert_eq!(read("memory/wiki/ws1/decisions/porta.md"), "Usar 8080.");
    assert_eq!(read("memory/db/indice.txt"), "índice");
    assert!(!data.path().join("vesta.json").exists());
}

#[tokio::test]
async fn an_electron_backup_restores() {
    electron("electron.zip", None).await;
}

#[tokio::test]
async fn a_protected_electron_backup_opens_with_its_password() {
    electron("electron.vesta", Some(PASSWORD)).await;
}

fn zip_of(app: &App, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let path = app.data.path().join(name);
    let mut zip = ZipWriter::new(File::create(&path).unwrap());
    for (name, text) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    path
}

#[tokio::test]
async fn bad_files_are_refused_and_nothing_escapes_the_data_folder() {
    let app = app();
    let manifest = ("restaurar/manifesto.json", r#"{"format":1,"counts":{}}"#);
    let refused = async |file: PathBuf| {
        let error = app.hub.ask(RestoreBackup { file, password: None }).await.unwrap_err();
        assert!(!app.data.path().join("restore-pending").exists());
        format!("{error:#}")
    };
    assert!(refused(zip_of(&app, "a.zip", &[("a.txt", "x")])).await.contains("não é um backup"));
    app.write("lixo.zip", "não é zip");
    assert!(refused(app.data.path().join("lixo.zip")).await.contains("não é um backup"));
    let newer = zip_of(&app, "b.zip", &[("restaurar/manifesto.json", r#"{"format":99}"#)]);
    assert!(refused(newer).await.contains("versão mais nova"));
    let empty = zip_of(&app, "c.zip", &[manifest, ("restaurar/vesta.json", "{}")]);
    assert!(refused(empty).await.contains("faltam as conversas"));

    let outside =
        ["restaurar/../../fora.txt", "restaurar/anexos/../../../fora.txt", "restaurar/..\\..\\fora.txt"];
    let mut files = vec![manifest, ("restaurar/vesta.json", r#"{"version":6,"chats":[]}"#)];
    files.extend(outside.map(|name| (name, "x")));
    let evil = zip_of(&app, "mal.zip", &files);
    assert!(matches!(restore(&app, &evil, None).await, Restore::Staged { .. }));
    for dir in [app.data.path(), app.data.path().parent().unwrap()] {
        assert!(!dir.join("fora.txt").exists());
    }
}

#[test]
fn a_half_extracted_folder_is_never_applied() {
    let dir = tempfile::tempdir().unwrap();
    common::write(dir.path(), "restore-pending/anexos/a.txt", "a");
    assert!(!apply_pending(dir.path()).unwrap());
    assert!(!dir.path().join("restore-pending").exists() && !dir.path().join("attachments").exists());
}
