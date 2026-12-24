//! Google Drive pelo cliente OAuth do próprio usuário. O escopo é `drive.file`: o VeSTA só vê o que ele criou.
//! Aqui: o que fica guardado, as chamadas com tentativas e as mensagens de erro.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use vesta_contract::backup::{DriveStatus, SetDriveClient};

use crate::{Options, files, secrets};

pub const FOLDER: &str = "VeSTA backups";
const TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct DriveUrls {
    pub auth: String,
    pub token: String,
    pub revoke: String,
    pub api: String,
    pub upload: String,
}

impl DriveUrls {
    pub fn google() -> Self {
        Self {
            auth: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            revoke: "https://oauth2.googleapis.com/revoke".into(),
            api: "https://www.googleapis.com/drive/v3".into(),
            upload: "https://www.googleapis.com/upload/drive/v3".into(),
        }
    }
}

pub type OpenBrowser = Arc<dyn Fn(&str) -> Result<()> + Send + Sync>;

/// O arquivo do Drive neste computador. A chave secreta e o token são guardados protegidos.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub client_id: String,
    pub client_secret: String,
    pub refresh_token: String,
    pub folder_id: String,
    pub email: String,
    pub name: String,
    pub connected_at: i64,
    pub error: String,
}

/// O Google respondeu com erro. A mensagem já diz o que fazer.
#[derive(Debug)]
pub struct Refused {
    pub status: StatusCode,
    pub message: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Refused {}

pub fn explain(status: StatusCode, body: &Value) -> Refused {
    let error = &body["error"];
    let reason =
        error["errors"][0]["reason"].as_str().or(error["status"].as_str()).or(error.as_str()).unwrap_or("");
    let text = error["message"].as_str().or(body["error_description"].as_str()).unwrap_or("");
    let message = if reason == "invalid_grant" {
        "O acesso ao Google Drive expirou ou foi revogado. Conecte de novo em Preferências → Backup.".into()
    } else if matches!(reason, "invalid_client" | "unauthorized_client") {
        "O Google recusou o cliente OAuth (ID ou chave secreta). Confira o JSON do cliente.".into()
    } else if ["accessNotConfigured", "SERVICE_DISABLED"]
        .iter()
        .any(|r| reason.contains(r) || text.contains(r))
    {
        "A Google Drive API está desativada no seu projeto do Google Cloud. Ative-a e tente de novo.".into()
    } else if reason == "storageQuotaExceeded" {
        "Seu Google Drive está cheio.".into()
    } else if status == StatusCode::UNAUTHORIZED {
        "O Google Drive recusou o acesso. Conecte de novo em Preferências → Backup.".into()
    } else if text.is_empty() {
        format!("Google Drive respondeu {}", status.as_u16())
    } else {
        format!("Google Drive respondeu {}: {text}", status.as_u16())
    };
    Refused { status, message }
}

pub fn transient(status: StatusCode) -> bool {
    matches!(status.as_u16(), 408 | 429) || status.is_server_error()
}

fn check_client(client_id: &str, client_secret: &str) -> Result<(String, String)> {
    let (id, secret) = (client_id.trim(), client_secret.trim());
    let word =
        |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !id.strip_suffix(".apps.googleusercontent.com").is_some_and(word) {
        bail!("O ID do cliente termina em .apps.googleusercontent.com");
    }
    if secret.len() < 10 || !word(secret) {
        bail!("Chave secreta do cliente inválida");
    }
    Ok((id.into(), secret.into()))
}

/// Só o cliente "App para computador" (`{ "installed": ... }`) serve.
fn parse_client(json: &str) -> Result<(String, String)> {
    const WRONG: &str = "Este arquivo não é o JSON do cliente OAuth do Google";
    let value: Value = serde_json::from_str(json).map_err(|_| anyhow!(WRONG))?;
    if value.get("web").is_some() {
        bail!("Este cliente é do tipo \"Aplicativo da Web\": crie um do tipo \"App para computador\"");
    }
    let client = &value["installed"];
    let field = |key: &str| client[key].as_str().context(WRONG);
    check_client(field("client_id")?, field("client_secret")?)
}

pub struct Drive {
    file: PathBuf,
    pub(crate) urls: DriveUrls,
    pub(crate) http: reqwest::Client,
    pub(crate) open_browser: OpenBrowser,
    pub(crate) retry_delays: Vec<Duration>,
    /// O token de acesso e até quando vale.
    pub(crate) access: tokio::sync::Mutex<Option<(String, Instant)>>,
    pub(crate) signing_in: AtomicBool,
}

impl Drive {
    pub fn new(data_dir: &Path, options: &Options) -> Self {
        Self {
            // Nome próprio: o app Electron guarda o dele, com outra proteção, em google-drive.json.
            file: data_dir.join("google-drive.dpapi.json"),
            urls: options.drive_urls.clone(),
            http: reqwest::Client::new(),
            open_browser: options.open_browser.clone(),
            retry_delays: options.retry_delays.clone(),
            access: Default::default(),
            signing_in: AtomicBool::new(false),
        }
    }

    pub(crate) fn saved(&self) -> Saved {
        std::fs::read(&self.file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub(crate) fn update(&self, change: impl FnOnce(&mut Saved)) -> Result<()> {
        let mut saved = self.saved();
        change(&mut saved);
        files::write_atomic(&self.file, &serde_json::to_vec_pretty(&saved)?)
    }

    pub fn status(&self) -> DriveStatus {
        let saved = self.saved();
        DriveStatus {
            configured: !saved.client_id.is_empty(),
            connected: !saved.client_id.is_empty() && !saved.refresh_token.is_empty(),
            email: saved.email,
            name: saved.name,
            folder: FOLDER.into(),
            connected_at: saved.connected_at,
            error: saved.error,
            signing_in: self.signing_in.load(std::sync::atomic::Ordering::SeqCst),
        }
    }

    /// Trocar de cliente sai da conta.
    pub fn set_client(&self, client: SetDriveClient) -> Result<()> {
        let (id, secret) = match client {
            SetDriveClient::Json(json) => parse_client(&json)?,
            SetDriveClient::Keys { client_id, client_secret } => check_client(&client_id, &client_secret)?,
        };
        let secret = secrets::seal(&secret)?;
        self.update(|saved| {
            if saved.client_id != id {
                *saved = Saved::default();
            }
            saved.client_id = id;
            saved.client_secret = secret;
            saved.error.clear();
        })?;
        if let Ok(mut access) = self.access.try_lock() {
            *access = None;
        }
        Ok(())
    }

    /// Falha passageira (rede, 408, 429, 5xx) é tentada de novo depois de uma espera.
    pub(crate) async fn send(&self, request: impl Fn() -> RequestBuilder) -> Result<Response> {
        let mut delays = self.retry_delays.iter();
        loop {
            let sent = request().send().await;
            let wait = match &sent {
                Ok(response) if !transient(response.status()) => None,
                Err(e) if e.is_timeout() => None,
                Ok(response) => delays.next().map(|delay| {
                    let after =
                        response.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse().ok());
                    after.filter(|s| *s > 0).map_or(*delay, |s: u64| Duration::from_secs(s.min(30)))
                }),
                Err(_) => delays.next().copied(),
            };
            match wait {
                Some(wait) => tokio::time::sleep(wait).await,
                None => {
                    return sent.map_err(|e| anyhow!("Sem resposta do Google Drive: {}", e.without_url()));
                }
            }
        }
    }

    /// Uma resposta de sucesso; o resto vira [`Refused`].
    pub(crate) async fn accept(response: Response) -> Result<Response> {
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let body = response.bytes().await.unwrap_or_default();
        Err(explain(status, &serde_json::from_slice(&body).unwrap_or(Value::Null)).into())
    }

    pub(crate) async fn json(response: Response) -> Result<Value> {
        let body = Self::accept(response).await?.bytes().await?;
        serde_json::from_slice(&body).context("O Google Drive respondeu algo ilegível")
    }

    /// Uma chamada com o token. Um token pode morrer antes da hora: tenta uma vez com um novo.
    pub(crate) async fn api(
        &self,
        method: Method,
        url: &str,
        query: &[(&str, &str)],
        body: Option<&Value>,
        headers: &[(&str, String)],
    ) -> Result<Response> {
        let mut retried = false;
        loop {
            let token = self.token().await?;
            let response = self
                .send(|| {
                    let mut request = self
                        .http
                        .request(method.clone(), url)
                        .query(query)
                        .bearer_auth(&token)
                        .timeout(TIMEOUT);
                    for (name, value) in headers {
                        request = request.header(*name, value);
                    }
                    match body {
                        Some(body) => {
                            request.header("content-type", "application/json").body(body.to_string())
                        }
                        None => request,
                    }
                })
                .await?;
            if response.status() == StatusCode::UNAUTHORIZED && !retried {
                retried = true;
                *self.access.lock().await = None;
                continue;
            }
            return Self::accept(response).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_desktop_client_is_accepted_and_errors_say_what_to_do() {
        let json = r#"{"installed":{"client_id":"abc-1.apps.googleusercontent.com","client_secret":"GOCSPX-x1y2z3w4v5"}}"#;
        assert_eq!(parse_client(json).unwrap().0, "abc-1.apps.googleusercontent.com");
        assert!(parse_client(r#"{"web":{}}"#).unwrap_err().to_string().contains("App para computador"));
        assert!(parse_client("{nada").is_err());
        assert!(check_client("abc", "GOCSPX-x1y2z3w4v5").is_err());
        assert!(check_client("a.apps.googleusercontent.com", "x").unwrap_err().to_string().contains("Chave"));
        let full = serde_json::json!({ "error": { "errors": [{ "reason": "storageQuotaExceeded" }] } });
        assert!(explain(StatusCode::FORBIDDEN, &full).message.contains("cheio"));
    }
}
