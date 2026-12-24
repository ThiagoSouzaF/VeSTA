//! Os backups no Drive: a pasta, o envio em partes (retomável), a lista, o rodízio e o download.

use std::{
    io::SeekFrom,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail};
use chrono::DateTime;
use reqwest::{Method, Response, StatusCode};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use vesta_contract::backup::DriveBackup;

use crate::{
    drive::{Drive, FOLDER, Refused, explain, transient},
    folder::PREFIX,
};

const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
/// O Google exige múltiplos de 256 KiB; é o máximo do arquivo que fica na memória.
const PART: u64 = 8 * 1024 * 1024;
const PART_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60 * 60);

impl Drive {
    fn files_url(&self) -> String {
        format!("{}/files", self.urls.api)
    }

    /// A pasta dos backups: achada pela marca, criada uma vez.
    pub(crate) async fn folder(&self) -> Result<String> {
        let saved = self.saved().folder_id;
        if !saved.is_empty() {
            let url = format!("{}/{saved}", self.files_url());
            match self.api(Method::GET, &url, &[("fields", "id,trashed")], None, &[]).await {
                Ok(response) => {
                    if Self::json(response).await?["trashed"] != true {
                        return Ok(saved);
                    }
                }
                // Só uma pasta que sumiu é procurada de novo; problema de acesso aparece como é.
                Err(e) if e.downcast_ref::<Refused>().is_some_and(|r| r.status == StatusCode::NOT_FOUND) => {}
                Err(e) => return Err(e),
            }
        }
        let q = format!(
            "mimeType='{FOLDER_MIME}' and appProperties has {{ key='vesta' and value='backups' }} and trashed=false"
        );
        let query = [("q", q.as_str()), ("fields", "files(id)"), ("spaces", "drive")];
        let found = Self::json(self.api(Method::GET, &self.files_url(), &query, None, &[]).await?).await?;
        let mut id = found["files"][0]["id"].as_str().map(str::to_owned);
        if id.is_none() {
            let body =
                json!({ "name": FOLDER, "mimeType": FOLDER_MIME, "appProperties": { "vesta": "backups" } });
            let made =
                self.api(Method::POST, &self.files_url(), &[("fields", "id")], Some(&body), &[]).await?;
            id = Self::json(made).await?["id"].as_str().map(str::to_owned);
        }
        let id = id.context("O Google Drive não criou a pasta")?;
        self.update(|s| s.folder_id = id.clone())?;
        Ok(id)
    }

    pub async fn upload(&self, file: &Path) -> Result<DriveBackup> {
        let parent = self.folder().await?;
        let size = tokio::fs::metadata(file).await.context("Backup não encontrado")?.len();
        let name = file.file_name().context("Backup inválido")?.to_string_lossy().into_owned();
        // Um backup protegido (.vesta) é só bytes, não um zip.
        let mime = if name.ends_with(".zip") { "application/zip" } else { "application/octet-stream" };
        let computer: String = std::env::var("COMPUTERNAME").unwrap_or_default().chars().take(100).collect();
        let body = json!({
            "name": name, "parents": [parent], "mimeType": mime,
            "appProperties": { "vesta": "backup", "computer": computer },
        });
        let headers =
            [("x-upload-content-type", mime.to_owned()), ("x-upload-content-length", size.to_string())];
        let url = format!("{}/files", self.urls.upload);
        let query = [("uploadType", "resumable"), ("fields", "id,name,size")];
        let start = self.api(Method::POST, &url, &query, Some(&body), &headers).await?;
        let session = start.headers().get("location").and_then(|v| v.to_str().ok());
        let session = session.context("O Google Drive não abriu o envio")?.to_owned();
        let done = self.send_parts(&session, file, size).await?;
        Ok(DriveBackup {
            id: done["id"].as_str().context("O Google Drive não confirmou o envio")?.into(),
            name,
            size,
            created_at: vesta_contract::now(),
            computer,
        })
    }

    /// Envia por partes. Quando uma quebra, pergunta quanto chegou e continua dali.
    async fn send_parts(&self, session: &str, file: &Path, size: u64) -> Result<Value> {
        let mut input = tokio::fs::File::open(file).await?;
        let mut offset = 0;
        let mut delays = self.retry_delays.iter();
        loop {
            let length = PART.min(size - offset);
            let mut part = vec![0; usize::try_from(length)?];
            input.seek(SeekFrom::Start(offset)).await?;
            input.read_exact(&mut part).await?;
            let mut request = self.http.put(session).timeout(PART_TIMEOUT).header("content-length", length);
            if size > 0 {
                request =
                    request.header("content-range", format!("bytes {offset}-{}/{size}", offset + length - 1));
            }
            let mut response = request.body(part).send().await.ok();
            if response.as_ref().is_none_or(|r| transient(r.status())) {
                let Some(delay) = delays.next() else {
                    bail!("O envio ao Google Drive falhou depois de várias tentativas")
                };
                tokio::time::sleep(*delay).await;
                let range = format!("bytes */{size}");
                let ask = || {
                    let put = self.http.put(session).timeout(PART_TIMEOUT).header("content-length", 0);
                    put.header("content-range", &range)
                };
                response = Some(self.send(ask).await?);
            } else {
                delays = self.retry_delays.iter();
            }
            let response = response.expect("há resposta ou já saiu");
            match response.status().as_u16() {
                200 | 201 => return Self::json(response).await,
                308 => offset = received(&response).min(size),
                _ => {
                    let status = response.status();
                    let body = response.bytes().await.unwrap_or_default();
                    return Err(explain(status, &serde_json::from_slice(&body).unwrap_or(Value::Null)).into());
                }
            }
        }
    }

    pub async fn list(&self) -> Result<Vec<DriveBackup>> {
        let parent = self.folder().await?;
        let q = format!("'{parent}' in parents and trashed=false and name contains '{PREFIX}'");
        let query = [
            ("q", q.as_str()),
            ("fields", "files(id,name,size,createdTime,appProperties)"),
            ("orderBy", "createdTime desc"),
            ("pageSize", "200"),
        ];
        let reply = Self::json(self.api(Method::GET, &self.files_url(), &query, None, &[]).await?).await?;
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let mut out: Vec<DriveBackup> = reply["files"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|f| DriveBackup {
                id: text(&f["id"]),
                name: text(&f["name"]),
                size: f["size"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0),
                created_at: DateTime::parse_from_rfc3339(&text(&f["createdTime"]))
                    .map_or(0, |d| d.timestamp_millis()),
                computer: text(&f["appProperties"]["computer"]),
            })
            .collect();
        out.sort_by_key(|b| std::cmp::Reverse(b.created_at));
        Ok(out)
    }

    /// Os mais antigos além de `keep` vão para a lixeira do Drive (o Google esvazia depois de 30 dias).
    pub async fn prune(&self, keep: usize) -> Result<()> {
        for old in self.list().await?.into_iter().skip(keep) {
            let url = format!("{}/{}", self.files_url(), old.id);
            self.api(Method::PATCH, &url, &[], Some(&json!({ "trashed": true })), &[]).await?;
        }
        Ok(())
    }

    /// Baixa para `dir`, gravando ao lado e renomeando: um download que falha não deixa meio backup.
    pub async fn download(&self, id: &str, dir: &Path) -> Result<PathBuf> {
        let item = self.list().await?.into_iter().find(|b| b.id == id);
        let item = item.context("Backup não encontrado no Google Drive")?;
        let safe = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
        let name: String = item.name.chars().map(|c| if safe(c) { c } else { '_' }).collect();
        let url = format!("{}/{}", self.files_url(), item.id);
        let token = self.token().await?;
        let get =
            || self.http.get(&url).query(&[("alt", "media")]).bearer_auth(&token).timeout(DOWNLOAD_TIMEOUT);
        let response = Self::accept(self.send(get).await?).await?;
        tokio::fs::create_dir_all(dir).await?;
        let (file, part) = (dir.join(&name), dir.join(format!("{name}.part")));
        let written = write_body(response, &part).await;
        let done = match written {
            Ok(()) => tokio::fs::rename(&part, &file).await.map_err(Into::into),
            Err(e) => Err(e),
        };
        if done.is_err() {
            let _ = tokio::fs::remove_file(&part).await;
        }
        done.context("O download do Google Drive falhou")?;
        Ok(file)
    }
}

async fn write_body(mut response: Response, to: &Path) -> Result<()> {
    let mut file = tokio::fs::File::create(to).await?;
    while let Some(chunk) = response.chunk().await? {
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    Ok(())
}

/// Do cabeçalho `Range: bytes=0-N`, quantos bytes chegaram.
fn received(response: &Response) -> u64 {
    let range = response.headers().get("range").and_then(|v| v.to_str().ok());
    range.and_then(|r| r.strip_prefix("bytes=0-")?.parse::<u64>().ok()).map_or(0, |last| last + 1)
}
