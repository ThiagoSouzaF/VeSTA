use serde_json::json;
use vesta_contract::{
    ai::Provider,
    chat::{ChatHead, Message, Role, TurnStatus},
    settings::Settings,
};
use vesta_store::{Store, import};

fn open() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("vesta.db")).unwrap();
    (dir, store)
}

fn message(n: usize) -> Message {
    Message { id: n.to_string(), text: format!("mensagem {n}"), ..Default::default() }
}

#[test]
fn pages_go_from_the_newest_to_the_oldest_and_updates_keep_the_place() {
    let (_dir, store) = open();
    store.save_chat(&ChatHead { id: "a".into(), ..Default::default() }).unwrap();
    for n in 0..5 {
        store.save_message("a", &message(n)).unwrap();
    }
    store.save_message("a", &Message { text: "mudou".into(), ..message(1) }).unwrap();

    let texts =
        |page: &vesta_contract::chat::Page| page.messages.iter().map(|m| m.text.clone()).collect::<Vec<_>>();
    let last = store.messages("a", None, 3).unwrap();
    assert_eq!(texts(&last), ["mensagem 2", "mensagem 3", "mensagem 4"]);
    let first = store.messages("a", last.before, 3).unwrap();
    assert_eq!(texts(&first), ["mensagem 0", "mudou"]);
    assert_eq!(first.before, None);
}

#[test]
fn search_reads_titles_and_messages_literally() {
    let (_dir, store) = open();
    for (id, title) in [("a", "Notas"), ("b", "Outro"), ("c", "Mais um")] {
        store.save_chat(&ChatHead { id: id.into(), title: title.into(), ..Default::default() }).unwrap();
    }
    store.save_message("b", &Message { text: "100% das NOTAS".into(), ..message(1) }).unwrap();
    let mut found = store.search_chats("notas").unwrap();
    found.sort();
    assert_eq!(found, ["a", "b"]);
    assert_eq!(store.search_chats("0%").unwrap(), ["b"]);
}

#[test]
fn deleting_a_chat_takes_its_messages() {
    let (_dir, store) = open();
    store.save_chat(&ChatHead { id: "a".into(), ..Default::default() }).unwrap();
    store.save_message("a", &Message { status: TurnStatus::Running, ..message(1) }).unwrap();
    assert_eq!(store.interrupted().unwrap().len(), 1);
    store.delete_chat("a").unwrap();
    assert!(store.interrupted().unwrap().is_empty());
    assert!(store.chat("a").is_err());
}

#[test]
fn the_electron_file_is_imported_once_and_left_alone() {
    let (dir, store) = open();
    let file = dir.path().join("vesta.json");
    let text = json!({
        "version": 6,
        "settings": { "theme": "aurora", "fontScale": 1.2, "followMax": 3, "futuro": 7 },
        "usage": { "daily": { "2026-11-01": { "codex": 1, "gemini": 2 } } },
        "projects": [{ "id": "p", "name": "Casa", "path": "C:\\casa", "createdAt": 1 }],
        "chats": [{
            "id": "a", "title": "Antiga", "provider": "codex", "model": null, "mode": "ask", "sessionId": null,
            "updatedAt": 5, "questId": "q", "novidade": { "x": 1 },
            "messages": [
                { "id": "1", "role": "user", "text": "oi", "createdAt": 1 },
                { "id": "2", "role": "assistant", "provider": "gemini", "text": "olá", "status": "done",
                  "activities": [{ "label": "Leu", "detail": null }] },
                { "id": "3", "role": "assistant", "text": 7 }
            ]
        }]
    })
    .to_string();
    std::fs::write(&file, &text).unwrap();

    let done = import(&store, &file).unwrap().unwrap();
    assert_eq!((done.chats, done.messages, done.items, done.skipped.len()), (1, 2, 1, 1));
    let chat = store.chat("a").unwrap();
    assert_eq!((chat.provider, chat.is_listed()), (Provider::Codex, false));
    assert_eq!(chat.extra["novidade"]["x"], 1);
    let page = store.messages("a", None, 10).unwrap();
    assert_eq!((page.messages[1].role, page.messages[1].provider), (Role::Assistant, None));
    let settings: Settings = store.record("settings").unwrap().unwrap();
    assert_eq!((settings.font_scale, settings.extra["futuro"].as_i64()), (1.2, Some(7)));

    let usage: serde_json::Value = store.record("usage").unwrap().unwrap();
    assert_eq!(usage["daily"]["2026-11-01"], json!({ "codex": 1 }), "IAs removidas não vêm junto");

    assert_eq!(import(&store, &file).unwrap(), None);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
}

#[test]
fn unreadable_data_is_set_aside_instead_of_stopping_everything() {
    let (_dir, store) = open();
    store.save_record("usage", &"texto").unwrap();
    assert_eq!(store.record::<u32>("usage").unwrap(), None);
    assert_eq!(store.record::<String>("usage.ilegivel").unwrap().as_deref(), Some("texto"));
    store.save_doc("teams", "a", &1).unwrap();
    store.save_doc("teams", "b", &"torto").unwrap();
    assert_eq!(store.docs::<u32>("teams").unwrap(), [1]);
}
