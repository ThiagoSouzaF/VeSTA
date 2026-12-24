use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};

use anyhow::{Result, bail};
use tempfile::{TempDir, tempdir};
use vesta_contract::{
    Event,
    attachments::{
        AttachmentFolder, AttachmentKind, CommitAttachments, DiscardAttachment, OpenAttachment, StageBytes,
        StagePaths,
    },
    chat::{ChatHead, GetChat},
    files::{Encoding, ListDir, ReadText, SearchFiles, WriteText, Written},
    project::{Project, Projects},
};
use vesta_hub::Hub;

use crate::{attachments::Vault, mount, paths::resolve, text, tree};

fn put(root: &Path, rel: &str, data: impl AsRef<[u8]>) {
    let file = root.join(rel);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, data).unwrap();
}

/// Junção: não exige privilégio, ao contrário do atalho simbólico.
fn junction(link: &Path, target: &Path) {
    let done = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
}

fn refused<T>(result: Result<T>) {
    let error = result.err().expect("devia recusar").to_string();
    assert!(error.contains("Caminho recusado"), "{error}");
}

fn saved(result: Result<Written>) -> String {
    match result.unwrap() {
        Written::Saved { version, .. } => version,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_relative_path_stays_inside_the_root() {
    let root = tempdir().unwrap();
    put(root.path(), "src/app.js", "x");
    let found = resolve(root.path(), ".\\src//app.js").unwrap();
    assert_eq!(found.rel, "src/app.js");
    assert_eq!(found.abs, fs::canonicalize(root.path().join("src/app.js")).unwrap());
    assert_eq!(resolve(root.path(), "").unwrap().rel, "");
    assert_eq!(resolve(root.path(), "novo/arquivo.txt").unwrap().rel, "novo/arquivo.txt");
    assert!(
        resolve(&root.path().join("nao"), "a").err().unwrap().to_string().contains("não está disponível")
    );

    let absolute = root.path().join("a.txt");
    for bad in [
        "C:\\Windows\\win.ini",
        "D:foo",
        "/etc/passwd",
        "\\\\server\\share\\x",
        "\\\\?\\C:\\x",
        absolute.to_str().unwrap(),
        "..",
        "../x",
        "a/../../x",
        "a\\..\\..\\x",
        "src/CON",
        "nul.txt",
        "aux",
        "con .txt",
        "COM1.log",
        "LPT9",
        "src/app.js:oculto",
        "a?.txt",
        "x.",
        "x ",
        "a\0b",
    ] {
        refused(resolve(root.path(), bad));
    }
}

#[test]
fn a_junction_that_leaves_the_root_is_refused() {
    let (root, outside) = (tempdir().unwrap(), tempdir().unwrap());
    put(outside.path(), "segredo.txt", "x");
    junction(&root.path().join("fora"), outside.path());
    for bad in ["fora", "fora/segredo.txt", "fora/novo.txt"] {
        refused(resolve(root.path(), bad));
    }
    refused(text::read(root.path(), "fora/segredo.txt"));
    refused(text::write(root.path(), "fora/x.txt", "x", None));
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1);

    let listing = tree::list(root.path(), "").unwrap();
    assert!(listing.entries[0].blocked);
    assert!(tree::search(root.path(), "segredo").unwrap().paths.is_empty());

    // Um atalho que fica dentro vale; um quebrado não serve para criar o destino.
    put(root.path(), "real/a.txt", "ok");
    junction(&root.path().join("dentro"), &root.path().join("real"));
    assert_eq!(text::read(root.path(), "dentro/a.txt").unwrap().text, "ok");
    let gone = outside.path().join("sumiu");
    fs::create_dir(&gone).unwrap();
    junction(&root.path().join("quebrado"), &gone);
    fs::remove_dir(&gone).unwrap();
    refused(resolve(root.path(), "quebrado/novo.txt"));
}

#[test]
fn a_folder_lists_folders_first_and_hides_git() {
    let root = tempdir().unwrap();
    for file in ["b10.txt", "b2.txt", "A.md", "z/inner.js", ".git/HEAD", "node_modules/x/index.js"] {
        put(root.path(), file, "bb");
    }
    let listing = tree::list(root.path(), "").unwrap();
    let names: Vec<_> = listing.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["node_modules", "z", "A.md", "b2.txt", "b10.txt"]);
    assert!(listing.entries[0].heavy);
    assert_eq!((listing.entries[2].size, listing.entries[2].modified > 0), (2, true));
    assert_eq!(tree::list(root.path(), "z").unwrap().entries[0].path, "z/inner.js");
    assert!(tree::list(root.path(), "A.md").unwrap_err().to_string().contains("não é uma pasta"));
    refused(tree::list(root.path(), ".."));
    assert_eq!(tree::search(root.path(), "INNER").unwrap().paths, ["z/inner.js"]);
    assert!(tree::search(root.path(), "index").unwrap().paths.is_empty(), "pasta pesada fica de fora");
}

#[test]
fn a_huge_folder_is_cut_and_says_so() {
    let root = tempdir().unwrap();
    for i in 0..tree::MAX_ENTRIES + 5 {
        put(root.path(), &format!("f{i}.txt"), "");
    }
    let listing = tree::list(root.path(), "").unwrap();
    assert_eq!((listing.entries.len(), listing.truncated, listing.total), (2000, true, 2005));
}

#[test]
fn reading_detects_the_format_and_refuses_what_is_not_text() {
    let root = tempdir().unwrap();
    let dir = root.path();
    put(dir, "bom.txt", b"\xef\xbb\xbfoi\r\nl\xc3\xa1\r\n");
    let file = text::read(dir, "bom.txt").unwrap();
    assert_eq!((file.text.as_str(), file.bom, file.crlf), ("oi\nlá\n", true, true));
    put(dir, "latin.txt", b"caf\xe9\n");
    let latin = text::read(dir, "latin.txt").unwrap();
    assert_eq!((latin.text.as_str(), latin.encoding), ("café\n", Encoding::Latin1));
    saved(text::write(dir, "latin.txt", "maçã\n", Some(&latin.version)));
    assert_eq!(fs::read(dir.join("latin.txt")).unwrap(), b"ma\xe7\xe3\n");

    put(dir, "bin.dat", [1, 2, 0, 3]);
    put(dir, "big.txt", vec![b'a'; text::MAX_BYTES + 1]);
    for (rel, why) in
        [("bin.dat", "binário"), ("big.txt", "2 MB"), ("nada.txt", "não existe"), ("", "não é um arquivo")]
    {
        let error = text::read(dir, rel).unwrap_err().to_string();
        assert!(error.contains(why), "{rel}: {error}");
    }
}

#[test]
fn writing_keeps_the_format_and_never_overwrites_outside_changes() {
    let root = tempdir().unwrap();
    let dir = root.path();
    put(dir, "a.txt", b"\xef\xbb\xbfum\r\ndois\r\n");
    let read = text::read(dir, "a.txt").unwrap();
    let version = saved(text::write(dir, "a.txt", "um\nTRÊS\n", Some(&read.version)));
    assert_eq!(fs::read(dir.join("a.txt")).unwrap(), "\u{feff}um\r\nTRÊS\r\n".as_bytes());
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1, "sem arquivo temporário");
    assert_eq!(text::read(dir, "a.txt").unwrap().version, version);

    fs::write(dir.join("a.txt"), "mudou fora\n").unwrap();
    for stale in [Some(version.as_str()), None] {
        let result = text::write(dir, "a.txt", "meu\n", stale).unwrap();
        assert!(matches!(result, Written::Conflict { version: Some(_) }));
    }
    assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "mudou fora\n");
    let gone = text::write(dir, "sumiu.txt", "x", Some(&version)).unwrap();
    assert_eq!(gone, Written::Conflict { version: None });

    fs::create_dir(dir.join("sub")).unwrap();
    saved(text::write(dir, "sub/novo.md", "# oi\n", None));
    assert!(text::write(dir, "nao/x.txt", "x", None).unwrap_err().to_string().contains("não existe"));
    assert!(text::write(dir, "sub", "x", None).unwrap_err().to_string().contains("não é um arquivo"));
    assert!(text::write(dir, "a.txt", &"x".repeat(text::MAX_BYTES + 1), None).is_err());
    refused(text::write(dir, "../fora.txt", "x", None));
}

const PNG_1X1: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\
\0\0\0\x0dIDATx\x9cc\xf8\xcf\xc0\xf0\x1f\0\x05\0\x01\xff\x89\x99=\x1d\0\0\0\0IEND\xaeB`\x82";

fn vault() -> (TempDir, Vault) {
    let dir = tempdir().unwrap();
    let vault = Vault::new(dir.path().join("attachments"));
    (dir, vault)
}

#[test]
fn staging_copies_and_refused_files_leave_nothing() {
    let (dir, vault) = vault();
    put(dir.path(), "src/foto.png", PNG_1X1);
    put(dir.path(), "src/falso.png", "texto");
    let paths = ["src/foto.png", "src", "src/nao.png", "src/falso.png"];
    let staged = vault.stage_paths(&paths.map(|p| dir.path().join(p).to_string_lossy().into_owned()));
    assert_eq!((staged.attachments.len(), staged.errors.len()), (1, 3));
    let att = &staged.attachments[0];
    assert_eq!((att.kind, att.thumb, att.width), (AttachmentKind::Image, true, Some(1)));
    assert!(dir.path().join("src/foto.png").exists(), "o original fica");
    let evil = vault.stage_bytes("..\\..\\..\\evil.txt", b"oi").unwrap();
    let staging = dir.path().join("attachments/_staging");
    assert_eq!((evil.name.as_str(), Path::new(&evil.path).parent()), ("evil.txt", Some(staging.as_path())));
    assert_eq!(fs::read_dir(&staging).unwrap().count(), 3, "foto, miniatura e texto");
}

#[test]
fn commit_is_all_or_nothing_and_stays_in_the_chat_folder() {
    let (dir, vault) = vault();
    let image = vault.stage_bytes("foto.png", PNG_1X1).unwrap();
    let note = vault.stage_bytes("nota.txt", b"frase").unwrap();
    assert!(vault.commit("../x", &[]).is_err());
    assert!(vault.commit("_staging", &[]).is_err());
    assert!(vault.commit("c", &["abcdefabcdef".into()]).is_err());
    let many: Vec<String> = (0..11).map(|i| format!("{i:012x}")).collect();
    assert!(vault.commit("c", &many).unwrap_err().to_string().contains("No máximo 10"));

    // Mudou na espera: nada é movido.
    fs::write(&image.path, "agora é texto").unwrap();
    assert!(vault.commit("c", &[note.id.clone(), image.id.clone()]).is_err());
    assert!(!dir.path().join("attachments/c").exists());
    fs::write(&image.path, PNG_1X1).unwrap();

    let sent = vault.commit("chat-1", &[image.id.clone(), note.id.clone(), note.id.clone()]).unwrap();
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|a| Path::new(&a.path).parent() == Some(&dir.path().join("attachments/chat-1"))));
    assert_eq!((sent[0].thumb, sent[0].height), (true, Some(1)));
    assert!(vault.file_of("chat-1", &note.id).is_ok());
    assert!(vault.file_of("chat-2", &note.id).is_err(), "outro chat não alcança");
    assert!(vault.file_of("chat-1", "..").is_err());
    assert!(!vault.remove_chat("../..").unwrap() && !vault.remove_chat("_staging").unwrap());
    assert!(vault.remove_chat("chat-1").unwrap());
}

#[test]
fn discard_sweep_and_prune_clean_what_nobody_sent() {
    let (dir, vault) = vault();
    let a = vault.stage_bytes("a.txt", b"x").unwrap();
    vault.stage_bytes("b.txt", b"y").unwrap();
    assert!(vault.discard(&a.id).unwrap());
    assert!(!vault.discard(&a.id).unwrap());
    assert_eq!(vault.sweep(SystemTime::now()).unwrap(), 0);
    assert_eq!(vault.sweep(SystemTime::now() + Duration::from_secs(25 * 3600)).unwrap(), 1);
    let keep = vault.stage_bytes("k.txt", b"k").unwrap();
    vault.commit("vivo", &[keep.id]).unwrap();
    put(dir.path(), "attachments/morto/x", "1");
    assert_eq!(vault.prune(&["vivo".into()]).unwrap(), 1);
    assert!(dir.path().join("attachments/vivo").exists() && !dir.path().join("attachments/morto").exists());
}

/// Um hub com os serviços de chat e de projetos de mentira.
fn hub_with(project: &Path, worktree: &Path) -> Hub {
    let hub = Hub::new(tokio::runtime::Handle::current());
    let chats = Arc::new(Mutex::new(vec![
        ChatHead { id: "c1".into(), project_id: Some("p1".into()), ..ChatHead::default() },
        ChatHead { id: "pessoal".into(), ..ChatHead::default() },
        ChatHead { id: "equipe".into(), project_id: Some("p1".into()), ..ChatHead::default() },
    ]));
    let dir = worktree.to_string_lossy().into_owned();
    chats.lock().unwrap()[2].extra.insert("workdir".into(), dir.into());
    hub.serve(move |GetChat(id)| {
        let found = chats.lock().unwrap().iter().find(|c| c.id == id).cloned();
        async move {
            match found {
                Some(chat) => Ok(chat),
                None => bail!("Chat não encontrado"),
            }
        }
    });
    let path = project.to_string_lossy().into_owned();
    hub.serve(move |_: Projects| {
        let project = Project { id: "p1".into(), path: path.clone(), ..Project::default() };
        async move { Ok(vec![project]) }
    });
    hub
}

#[tokio::test]
async fn the_root_comes_from_the_chat() {
    let (project, worktree, data) = (tempdir().unwrap(), tempdir().unwrap(), tempdir().unwrap());
    put(project.path(), "a.txt", "oi\n");
    put(worktree.path(), "b.txt", "da equipe\n");
    let hub = hub_with(project.path(), worktree.path());
    mount(&hub, data.path(), data.path());
    let list = |chat: &str| hub.ask(ListDir { chat: chat.into(), dir: String::new() });

    assert_eq!(list("c1").await.unwrap().entries[0].name, "a.txt");
    assert_eq!(list("equipe").await.unwrap().entries[0].name, "b.txt");
    assert!(list("pessoal").await.unwrap().no_project);
    assert!(list("nada").await.is_err());
    let error = hub.ask(ReadText { chat: "pessoal".into(), path: "a.txt".into() }).await.unwrap_err();
    assert!(error.to_string().contains("não tem uma pasta"));
    assert!(hub.ask(SearchFiles { chat: "pessoal".into(), query: "a".into() }).await.is_err());

    let read = hub.ask(ReadText { chat: "c1".into(), path: "a.txt".into() }).await.unwrap();
    let write = |text: &str| {
        let version = Some(read.version.clone());
        hub.ask(WriteText { chat: "c1".into(), path: "a.txt".into(), text: text.into(), version })
    };
    // Duas gravações a partir da mesma leitura: só uma passa.
    let (one, two) = tokio::join!(write("um\n"), write("dois\n"));
    let conflicts =
        [one.unwrap(), two.unwrap()].iter().filter(|w| matches!(w, Written::Conflict { .. })).count();
    assert_eq!(conflicts, 1);
}

#[tokio::test]
async fn attachments_go_through_the_hub_and_leave_with_the_chat() {
    let data = tempdir().unwrap();
    let hub = Hub::new(tokio::runtime::Handle::current());
    mount(&hub, data.path(), data.path());
    let staged = hub.ask(StageBytes { name: "a.txt".into(), bytes: b"x".to_vec() }).await.unwrap();
    assert!(hub.ask(StagePaths(vec!["nao-existe".into()])).await.unwrap().attachments.is_empty());
    assert!(!hub.ask(DiscardAttachment("ffffffffffff".into())).await.unwrap());
    hub.ask(CommitAttachments { chat: "c".into(), ids: vec![staged.id] }).await.unwrap();
    let folder = hub.ask(AttachmentFolder("c".into())).await.unwrap();
    assert!(Path::new(&folder).is_dir());
    assert!(hub.ask(OpenAttachment { chat: "c".into(), id: "ffffffffffff".into() }).await.is_err());

    hub.emit(Event::ChatRemoved { chat: "c".into() });
    for _ in 0..100 {
        if !Path::new(&folder).exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("os anexos ficaram");
}
