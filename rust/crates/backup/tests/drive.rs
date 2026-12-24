//! A cópia no Google Drive, contra um Google de mentira.

mod common;
#[path = "common/google.rs"]
mod google;

use std::sync::{Arc, Mutex};

use common::{App, app_with};
use google::{CLIENT_ID, CLIENT_SECRET, State};
use reqwest::Url;
use vesta_contract::backup::*;

/// O "navegador": confere o pedido e volta ao VeSTA como o Google faria, depois de um intruso tentar primeiro.
fn browser(google: Arc<Mutex<State>>) -> vesta_backup::OpenBrowser {
    Arc::new(move |url| {
        let url = Url::parse(url)?;
        let get = |key: &str| url.query_pairs().find(|(k, _)| k == key).unwrap().1.into_owned();
        assert_eq!(get("scope"), "https://www.googleapis.com/auth/drive.file");
        assert_eq!(get("code_challenge_method"), "S256");
        let (redirect, state) = (get("redirect_uri"), get("state"));
        assert!(redirect.starts_with("http://127.0.0.1:"));
        let answer = {
            let mut google = google.lock().unwrap();
            google.challenge = get("code_challenge");
            if google.deny { "error=access_denied" } else { "code=codigo" }
        };
        tokio::spawn(async move {
            let forged = reqwest::get(format!("{redirect}/?code=forjado&state=outro")).await.unwrap();
            assert_eq!(forged.status(), 400);
            reqwest::get(format!("{redirect}/?{answer}&state={state}")).await.unwrap();
        });
        Ok(())
    })
}

async fn configured() -> (App, Arc<Mutex<State>>) {
    let (urls, google) = google::start().await;
    let app = app_with(urls, browser(google.clone()));
    let client = SetDriveClient::Keys { client_id: CLIENT_ID.into(), client_secret: CLIENT_SECRET.into() };
    assert!(app.hub.ask(client).await.unwrap().drive.configured);
    (app, google)
}

async fn connected() -> (App, Arc<Mutex<State>>) {
    let (app, google) = configured().await;
    let drive = app.hub.ask(ConnectDrive).await.unwrap().drive;
    assert_eq!((drive.connected, drive.email.as_str()), (true, "pessoa@exemplo.com"));
    (app, google)
}

#[tokio::test]
async fn a_backup_goes_to_the_drive_resumes_rotates_and_comes_back() {
    let (app, google) = connected().await;
    let disk = app.read("google-drive.dpapi.json");
    assert!(!disk.contains(CLIENT_SECRET) && !disk.contains("rt-permanente"));
    app.hub.ask(SaveBackupConfig(BackupConfig { keep: 3, ..BackupConfig::default() })).await.unwrap();
    {
        let mut google = google.lock().unwrap();
        google.break_upload = true;
        google.fail_api = 2;
        google.access.clear();
    }
    for _ in 0..4 {
        let last = app.hub.ask(BackupNow).await.unwrap().last;
        assert_eq!(last.drive_error, "");
        assert!(last.drive_at > 0);
    }
    let list = app.hub.ask(DriveBackups).await.unwrap();
    assert_eq!(list.len(), 3, "o mais antigo vai para a lixeira");
    assert_eq!(google.lock().unwrap().files.iter().filter(|(_, f)| f.meta["trashed"] == true).count(), 1);

    google.lock().unwrap().fail_api = 1;
    let file = app.hub.ask(DownloadBackup(list[0].id.clone())).await.unwrap();
    let sent = std::fs::read(app.folder().join(&list[0].name)).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), sent, "os mesmos bytes, apesar do envio quebrado");
    assert!(app.hub.ask(DownloadBackup("../../etc".into())).await.is_err());
    assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1, "nenhum .part sobrando");
}

#[tokio::test]
async fn a_drive_failure_never_undoes_the_backup_and_revoked_access_asks_to_reconnect() {
    let (app, google) = connected().await;
    {
        let mut google = google.lock().unwrap();
        google.refresh.clear();
        google.access.clear();
    }
    let state = app.hub.ask(BackupNow).await.unwrap();
    assert!(state.last.last_at > 0 && state.last.last_error.is_empty());
    assert!(state.last.drive_error.contains("expirou ou foi revogado"), "{}", state.last.drive_error);
    assert!(!state.drive.connected && state.drive.error.contains("Conecte de novo"));
    assert_eq!(app.hub.ask(ListBackups).await.unwrap().len(), 1);

    let drive = app.hub.ask(DisconnectDrive).await.unwrap().drive;
    assert!(drive.configured && !drive.connected, "o cliente fica: reconectar é um clique");
    let error = app.hub.ask(DriveBackups).await.unwrap_err();
    assert!(error.to_string().contains("Conecte o Google Drive"));
}

#[tokio::test]
async fn refusing_the_sign_in_leaves_it_disconnected() {
    let (app, google) = configured().await;
    google.lock().unwrap().deny = true;
    let error = app.hub.ask(ConnectDrive).await.unwrap_err();
    assert!(error.to_string().contains("não autorizou"), "{error:#}");
    assert!(!app.hub.ask(GetBackupState).await.unwrap().drive.connected);
}
