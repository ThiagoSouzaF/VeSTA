//! Skills de um link do GitHub: uma skill (pasta ou SKILL.md) ou um repositório com várias. Repositórios públicos vão
//! pela API; quando ela falha (privado, limite), pelo `gh` já logado. Nada é enviado além dos pedidos dos arquivos.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine;
use futures::{FutureExt, StreamExt, TryStreamExt, future::BoxFuture, stream};
use serde_json::Value;
use vesta_contract::skills::Source;

use crate::{
    format::{self, MAX_FILE_BYTES, MAX_FILES, MAX_TOTAL_BYTES},
    sources::{Candidate, FileRef},
};

const MAX_SKILLS: usize = 200;
/// Teto de uma resposta baixada (a árvore de um repositório grande cabe folgada).
const MAX_DOWNLOAD: usize = 20_000_000;

pub trait Net: Send + Sync {
    /// `endpoint` da API, sem o domínio.
    fn json<'a>(&'a self, endpoint: &'a str) -> BoxFuture<'a, Result<Value>>;
    fn raw<'a>(
        &'a self,
        owner: &'a str,
        repo: &'a str,
        git_ref: &'a str,
        path: &'a str,
    ) -> BoxFuture<'a, Result<String>>;
}

#[derive(Debug, PartialEq)]
pub struct Link {
    pub owner: String,
    pub repo: String,
    /// `None`: o branch padrão.
    pub git_ref: Option<String>,
    pub path: String,
}

fn decode(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = segment.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(byte) if bytes[i] == b'%' => {
                out.push(byte);
                i += 3;
            }
            _ => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn encode(segment: &str) -> String {
    let keep = |b: u8| b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b);
    segment.bytes().map(|b| if keep(b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Um link para um arquivo aponta para a pasta da skill que o contém.
fn folder_of(path: &str) -> String {
    let path = path.trim_end_matches('/');
    if path.to_lowercase().ends_with(".md") {
        path.rsplit_once('/').map_or("", |(dir, _)| dir).to_owned()
    } else {
        path.to_owned()
    }
}

pub fn parse_url(input: &str) -> Option<Link> {
    let url = reqwest::Url::parse(input.trim()).ok()?;
    let parts: Vec<String> = url.path_segments()?.filter(|p| !p.is_empty()).map(decode).collect();
    let name = |s: &str| {
        !matches!(s, "." | "..") && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    let link = |owner: &str, repo: &str, git_ref: Option<&String>, path: String| {
        let repo = repo.strip_suffix(".git").unwrap_or(repo);
        (name(owner) && name(repo)).then(|| Link {
            owner: owner.into(),
            repo: repo.into(),
            git_ref: git_ref.cloned(),
            path,
        })
    };
    match (url.host_str()?, parts.as_slice()) {
        ("raw.githubusercontent.com", [owner, repo, git_ref, rest @ ..]) => {
            link(owner, repo, Some(git_ref), folder_of(&rest.join("/")))
        }
        ("github.com" | "www.github.com", [owner, repo]) => link(owner, repo, None, String::new()),
        ("github.com" | "www.github.com", [owner, repo, kind, git_ref, rest @ ..]) => {
            let path = rest.join("/");
            match kind.as_str() {
                "tree" => link(owner, repo, Some(git_ref), path.trim_end_matches('/').to_owned()),
                "blob" => link(owner, repo, Some(git_ref), folder_of(&path)),
                _ => None,
            }
        }
        _ => None,
    }
}

pub fn license(info: &Value) -> String {
    info["license"]["spdx_id"].as_str().filter(|l| *l != "NOASSERTION").unwrap_or_default().to_owned()
}

pub struct Found {
    pub label: String,
    pub truncated: bool,
    pub candidates: Vec<Candidate>,
}

struct Blob {
    path: String,
    size: u64,
}

/// Os arquivos da pasta da skill, menos os de outra skill abaixo dela.
fn files_of(dir: &str, blobs: &[Blob], skill_dirs: &[String]) -> Vec<FileRef> {
    let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
    let nested: Vec<String> = skill_dirs
        .iter()
        .filter(|o| o.as_str() != dir && o.starts_with(&prefix))
        .map(|o| format!("{o}/"))
        .collect();
    blobs
        .iter()
        .filter(|b| b.path.starts_with(&prefix) && !nested.iter().any(|n| b.path.starts_with(n)))
        .filter(|b| &b.path[prefix.len()..] != "SKILL.md")
        .map(|b| FileRef {
            path: b.path[prefix.len()..].to_owned(),
            repo_path: b.path.clone(),
            size: b.size,
            text: None,
        })
        .collect()
}

async fn candidate(net: &dyn Net, link: &Link, git_ref: &str, dir: &str, label: &str) -> Result<Candidate> {
    let path = if dir.is_empty() { "SKILL.md".to_owned() } else { format!("{dir}/SKILL.md") };
    let text = net.raw(&link.owner, &link.repo, git_ref, &path).await?;
    let parsed = format::parse(&text);
    let folder = dir.rsplit('/').next().filter(|f| !f.is_empty()).unwrap_or(&link.repo);
    let slash = if dir.is_empty() { "" } else { "/" };
    Ok(Candidate {
        name: format::skill_name(parsed.get("name"), folder),
        description: format::clip(parsed.get("description"), 600),
        source: Source {
            kind: "github".into(),
            label: label.into(),
            url: format!("https://github.com/{}/{}/tree/{git_ref}{slash}{dir}", link.owner, link.repo),
            path: dir.into(),
            license: String::new(),
        },
        fetch: Some((link.owner.clone(), link.repo.clone(), git_ref.into())),
        text,
        ..Default::default()
    })
}

pub async fn scan(url: &str, net: &dyn Net) -> Result<Found> {
    let link = parse_url(url)
        .context("Link do GitHub não reconhecido. Use o endereço de um repositório, pasta ou SKILL.md.")?;
    let repo = format!("repos/{}/{}", link.owner, link.repo);
    let info = net.json(&repo).await?;
    let git_ref = link.git_ref.clone().or_else(|| info["default_branch"].as_str().map(str::to_owned));
    let git_ref = git_ref.unwrap_or_else(|| "main".into());
    let tree = net.json(&format!("{repo}/git/trees/{}?recursive=1", encode(&git_ref))).await?;
    let blobs: Vec<Blob> = tree["tree"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["type"] == "blob")
        .filter_map(|t| {
            Some(Blob { path: t["path"].as_str()?.to_owned(), size: t["size"].as_u64().unwrap_or(0) })
        })
        .collect();
    let prefix = if link.path.is_empty() { String::new() } else { format!("{}/", link.path) };
    let skill_dirs: Vec<String> = blobs
        .iter()
        .filter(|b| b.path.starts_with(&prefix))
        .filter_map(|b| match b.path.strip_suffix("SKILL.md")? {
            "" => Some(String::new()),
            dir => dir.strip_suffix('/').map(str::to_owned),
        })
        .collect();
    if skill_dirs.is_empty() {
        bail!("Nenhuma SKILL.md encontrada nesse link.");
    }
    let folder = link.path.split('/').rfind(|p| !p.is_empty() && *p != "skills");
    let label = match folder {
        Some(folder) => format!("{}/{} · {folder}", link.owner, link.repo),
        None => format!("{}/{}", link.owner, link.repo),
    };
    let dirs = skill_dirs.iter().take(MAX_SKILLS);
    // Em caixas: sem elas o compilador não prova que o futuro pode ir para outra thread.
    let pending: Vec<BoxFuture<Result<Candidate>>> =
        dirs.map(|dir| candidate(net, &link, &git_ref, dir, &label).boxed()).collect();
    let mut candidates: Vec<Candidate> = stream::iter(pending).buffered(8).try_collect().await?;
    let license = license(&info);
    for (c, dir) in candidates.iter_mut().zip(&skill_dirs) {
        let files = files_of(dir, &blobs, &skill_dirs);
        c.has_scripts = files.iter().any(|f| format::is_script(&f.path));
        let (text, other): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| format::is_text_file(&f.path));
        c.files = text;
        c.skipped = other.into_iter().map(|f| f.path).collect();
        c.source.license.clone_from(&license);
    }
    Ok(Found { label, truncated: tree["truncated"].as_bool().unwrap_or(false), candidates })
}

/// Baixa os arquivos de apoio de um candidato escolhido, dentro dos limites.
pub async fn fetch_files(c: &mut Candidate, net: &dyn Net) -> Result<()> {
    let Some((owner, repo, git_ref)) = c.fetch.clone() else { return Ok(()) };
    let mut total = 0;
    let mut kept = Vec::new();
    for mut file in std::mem::take(&mut c.files) {
        if kept.len() >= MAX_FILES || file.size > MAX_FILE_BYTES || total + file.size > MAX_TOTAL_BYTES {
            c.skipped.push(file.path);
            continue;
        }
        total += file.size;
        if file.text.is_none() {
            file.text = Some(net.raw(&owner, &repo, &git_ref, &file.repo_path).await?);
        }
        kept.push(file);
    }
    c.files = kept;
    Ok(())
}

/// A rede de verdade: HTTP primeiro, `gh api` como reserva.
pub struct Web(reqwest::Client);

impl Web {
    pub fn new() -> Self {
        let client = reqwest::Client::builder().user_agent("VeSTA").timeout(Duration::from_secs(30)).build();
        Self(client.expect("o cliente HTTP só usa opções fixas"))
    }

    async fn get(&self, url: &str) -> Result<(u16, Vec<u8>)> {
        let request = self.0.get(url).header("accept", "application/vnd.github+json");
        let mut response = request.send().await?;
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if body.len() + chunk.len() > MAX_DOWNLOAD {
                bail!("A resposta do GitHub é grande demais.");
            }
            body.extend_from_slice(&chunk);
        }
        Ok((response.status().as_u16(), body))
    }
}

async fn via_gh(endpoint: &str) -> Option<Value> {
    let mut command = vesta_proc::command("gh");
    command.args(["api", endpoint]).kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(30), command.output()).await.ok()?.ok()?;
    output.status.success().then(|| serde_json::from_slice(&output.stdout).ok()).flatten()
}

impl Net for Web {
    fn json<'a>(&'a self, endpoint: &'a str) -> BoxFuture<'a, Result<Value>> {
        async move {
            let status = match self.get(&format!("https://api.github.com/{endpoint}")).await {
                Ok((200..300, body)) => return Ok(serde_json::from_slice(&body)?),
                Ok((status, _)) => status,
                Err(_) => 0,
            };
            if let Some(value) = via_gh(endpoint).await {
                return Ok(value);
            }
            bail!(match status {
                404 => "Repositório não encontrado (ou privado sem login no GitHub CLI).",
                403 => "O GitHub limitou as consultas. Tente de novo em alguns minutos.",
                _ => "Não foi possível falar com o GitHub.",
            })
        }
        .boxed()
    }

    fn raw<'a>(
        &'a self,
        owner: &'a str,
        repo: &'a str,
        git_ref: &'a str,
        path: &'a str,
    ) -> BoxFuture<'a, Result<String>> {
        async move {
            let file = path.split('/').map(encode).collect::<Vec<_>>().join("/");
            let url = format!("https://raw.githubusercontent.com/{owner}/{repo}/{}/{file}", encode(git_ref));
            if let Ok((200..300, body)) = self.get(&url).await {
                return Ok(String::from_utf8_lossy(&body).into_owned());
            }
            let endpoint = format!("repos/{owner}/{repo}/contents/{file}?ref={}", encode(git_ref));
            let content =
                via_gh(&endpoint).await.and_then(|v| v["content"].as_str().map(|c| c.replace('\n', "")));
            let bytes = content.and_then(|c| base64::engine::general_purpose::STANDARD.decode(c).ok());
            let bytes = bytes.with_context(|| format!("Não foi possível baixar {path} do GitHub."))?;
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        }
        .boxed()
    }
}
