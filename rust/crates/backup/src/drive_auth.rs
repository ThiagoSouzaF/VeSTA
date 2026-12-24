//! O login do Google para apps instalados: navegador do sistema, retorno em 127.0.0.1 uma vez só e PKCE.

use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::{Method, Url};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use vesta_contract::now;

use crate::{
    drive::{Drive, Refused},
    secrets,
};

const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
const SIGN_IN: Duration = Duration::from_secs(5 * 60);
const NOT_CONNECTED: &str = "Conecte o Google Drive em Preferências → Backup";

pub fn open_in_browser(url: &str) -> Result<()> {
    vesta_proc::command("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn()
        .context("Não deu para abrir o navegador")?;
    Ok(())
}

fn random(length: usize) -> Result<String> {
    let mut bytes = vec![0u8; length];
    getrandom::fill(&mut bytes).map_err(|e| anyhow!("Sem números aleatórios: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// Só o retorno do Google com o `state` deste login encerra a espera; o resto (outro programa, uma aba velha) é
/// ignorado.
async fn answer(mut stream: TcpStream, state: String, found: mpsc::Sender<Result<String>>) -> Result<()> {
    let mut request = Vec::new();
    let mut chunk = [0u8; 2048];
    while !request.windows(4).any(|w| w == b"\r\n\r\n") && request.len() < 16 * 1024 {
        match stream.read(&mut chunk).await? {
            0 => break,
            n => request.extend_from_slice(&chunk[..n]),
        }
    }
    let line = String::from_utf8_lossy(&request);
    let target = line.split_whitespace().nth(1).context("pedido vazio")?;
    let url = Url::parse(&format!("http://127.0.0.1{target}"))?;
    let get = |key: &str| url.query_pairs().find(|(k, _)| k == key).map(|(_, v)| v.into_owned());
    let (status, page, result) = if url.path() != "/" {
        ("404 Not Found", "", None)
    } else if get("state") != Some(state) {
        ("400 Bad Request", "", None)
    } else if let Some(code) = get("code") {
        ("200 OK", "Google Drive conectado ao VeSTA. Pode fechar esta aba.", Some(Ok(code)))
    } else {
        let why = if get("error").as_deref() == Some("access_denied") {
            "Você não autorizou o acesso ao Google Drive"
        } else {
            "O Google não completou o login"
        };
        ("200 OK", "Não foi possível conectar. Volte ao VeSTA.", Some(Err(anyhow!(why))))
    };
    let body = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>VeSTA</title>\
         <body style=\"font:16px sans-serif;background:#111;color:#eee;padding:40px\">{page}</body>"
    );
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(reply.as_bytes()).await?;
    stream.shutdown().await?;
    if let Some(result) = result {
        let _ = found.send(result).await;
    }
    Ok(())
}

impl Drive {
    /// Os dados do cliente, com a chave aberta. Nunca vão para log.
    fn client(&self) -> Result<(String, String)> {
        let saved = self.saved();
        if saved.client_id.is_empty() {
            bail!("Primeiro informe o cliente OAuth do Google");
        }
        Ok((saved.client_id, secrets::unseal(&saved.client_secret)?))
    }

    async fn grant(&self, fields: &[(&str, &str)]) -> Result<Value> {
        let response = self.send(|| self.http.post(&self.urls.token).form(fields).timeout(SIGN_IN)).await?;
        Self::json(response).await
    }

    pub(crate) async fn token(&self) -> Result<String> {
        let mut access = self.access.lock().await;
        if let Some((token, until)) = access.as_ref()
            && *until > Instant::now()
        {
            return Ok(token.clone());
        }
        let saved = self.saved();
        if saved.client_id.is_empty() || saved.refresh_token.is_empty() {
            bail!(NOT_CONNECTED);
        }
        let (id, secret) = self.client()?;
        let refresh = secrets::unseal(&saved.refresh_token)?;
        let fields = [
            ("client_id", id.as_str()),
            ("client_secret", &secret),
            ("refresh_token", &refresh),
            ("grant_type", "refresh_token"),
        ];
        match self.grant(&fields).await {
            Ok(reply) => Ok(remember(&mut access, &reply)?),
            Err(e) => {
                let refused = e.downcast_ref::<Refused>();
                // Acesso revogado: a tela passa a mostrar "desconectado" e o motivo.
                if let Some(r) =
                    refused.filter(|r| r.status.as_u16() == 401 || r.message.contains("revogado"))
                {
                    self.update(|saved| {
                        saved.refresh_token.clear();
                        saved.error = r.message.clone();
                    })?;
                }
                Err(e)
            }
        }
    }

    /// Abre o navegador e espera o retorno. `waiting` avisa a tela de que o login começou.
    pub async fn connect(&self, waiting: impl FnOnce()) -> Result<()> {
        let client = self.client()?;
        if self.signing_in.swap(true, Ordering::SeqCst) {
            bail!("O login no Google já está aberto no navegador");
        }
        waiting();
        let done = self.sign_in(client).await;
        self.signing_in.store(false, Ordering::SeqCst);
        done
    }

    async fn sign_in(&self, (id, secret): (String, String)) -> Result<()> {
        let (verifier, state) = (random(48)?, random(16)?);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let redirect = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
        let url = Url::parse_with_params(
            &self.urls.auth,
            [
                ("client_id", id.as_str()),
                ("redirect_uri", &redirect),
                ("response_type", "code"),
                ("scope", SCOPE),
                ("access_type", "offline"),
                ("prompt", "consent"),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
                ("state", &state),
            ],
        )?;
        (self.open_browser)(url.as_str())?;
        let (found, mut code) = mpsc::channel(1);
        let accept = async {
            loop {
                let (stream, _) = listener.accept().await?;
                // Cada conexão à parte: o navegador pode abrir uma e não mandar nada.
                tokio::spawn(answer(stream, state.clone(), found.clone()));
            }
        };
        let code = tokio::select! {
            code = code.recv() => code.expect("o emissor continua vivo")?,
            failed = accept => { let failed: Result<()> = failed; failed?; bail!("O login no Google falhou") }
            () = tokio::time::sleep(SIGN_IN) => bail!("O login no Google não foi concluído a tempo"),
        };
        let reply = self
            .grant(&[
                ("client_id", &id),
                ("client_secret", &secret),
                ("code", &code),
                ("code_verifier", &verifier),
                ("redirect_uri", &redirect),
                ("grant_type", "authorization_code"),
            ])
            .await?;
        let refresh = reply["refresh_token"].as_str().context(
            "O Google não devolveu a permissão permanente. Remova o VeSTA em myaccount.google.com/permissions e \
             conecte de novo.",
        )?;
        remember(&mut *self.access.lock().await, &reply)?;
        let sealed = secrets::seal(refresh)?;
        self.update(|saved| {
            saved.refresh_token = sealed;
            saved.connected_at = now();
            saved.folder_id.clear();
            saved.error.clear();
        })?;
        let url = format!("{}/about", self.urls.api);
        let about =
            self.api(Method::GET, &url, &[("fields", "user(emailAddress,displayName)")], None, &[]).await;
        let about = Self::json(about?).await?;
        self.update(|saved| {
            saved.email = about["user"]["emailAddress"].as_str().unwrap_or_default().into();
            saved.name = about["user"]["displayName"].as_str().unwrap_or_default().into();
        })?;
        self.folder().await?;
        Ok(())
    }

    pub async fn disconnect(&self) -> Result<()> {
        if let Ok(refresh) = secrets::unseal(&self.saved().refresh_token) {
            // Sem rede, sai daqui assim mesmo.
            let _ = self
                .send(|| {
                    self.http.post(&self.urls.revoke).form(&[("token", refresh.as_str())]).timeout(SIGN_IN)
                })
                .await;
        }
        *self.access.lock().await = None;
        self.update(|saved| {
            let keep = (std::mem::take(&mut saved.client_id), std::mem::take(&mut saved.client_secret));
            *saved = Default::default();
            (saved.client_id, saved.client_secret) = keep;
        })
    }
}

fn remember(access: &mut Option<(String, Instant)>, reply: &Value) -> Result<String> {
    let token = reply["access_token"].as_str().context("O Google não devolveu o acesso")?.to_owned();
    let life = reply["expires_in"].as_u64().unwrap_or(3600).saturating_sub(60).max(60);
    *access = Some((token.clone(), Instant::now() + Duration::from_secs(life)));
    Ok(token)
}
