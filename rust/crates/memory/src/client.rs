//! As conversas com o servidor: ferramentas MCP (Streamable HTTP), eventos de ciclo de vida, perfil e o gancho `stop`.

use std::{
    collections::HashSet,
    process::Stdio,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use reqwest::{RequestBuilder, StatusCode};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use vesta_contract::{ai::Provider, memory::Endpoint};

use crate::{
    protocol::{HookEvent, agent_name, batch_item},
    server::Server,
    spool,
    text::payload_error,
};

const CALL_TIMEOUT: Duration = Duration::from_secs(20);

enum Failure {
    /// Vale uma nova conexão. Um tempo esgotado nunca entra aqui: a chamada pode estar rodando no servidor.
    Broken(anyhow::Error),
    Other(anyhow::Error),
}

pub struct Client {
    pub server: Server,
    http: reqwest::Client,
    /// Aberta a sessão MCP: o id dela, quando o servidor usa um.
    session: tokio::sync::Mutex<Option<Option<String>>>,
    next_id: AtomicU64,
    ensured: Mutex<HashSet<String>>,
}

impl Client {
    pub fn new(server: Server) -> Result<Self> {
        Ok(Self {
            server,
            // Um proxy do sistema não pode ficar entre o VeSTA e o servidor local.
            http: reqwest::Client::builder().no_proxy().build()?,
            session: Default::default(),
            next_id: AtomicU64::new(1),
            ensured: Default::default(),
        })
    }

    /// O servidor de pé. Quando ele acaba de subir, a fila em disco é entregue em segundo plano.
    pub async fn endpoint(&self) -> Result<Endpoint> {
        let (endpoint, fresh) = self.server.ensure(&self.http).await?;
        if fresh && spool::count(self.server.dir()) > 0 {
            let (exe, dir, to) = (self.server.exe.clone(), self.server.dir.clone(), endpoint.clone());
            tokio::spawn(async move { spool::drain(&exe, &dir, &to).await });
        }
        Ok(endpoint)
    }

    /// Uma rota HTTP do servidor, já autenticada.
    async fn route(&self, method: reqwest::Method, path: &str) -> Result<RequestBuilder> {
        let endpoint = self.endpoint().await?;
        let url = format!("{}{path}", endpoint.url.trim_end_matches("/mcp"));
        Ok(self.http.request(method, url).bearer_auth(endpoint.token))
    }

    async fn post(&self, session: Option<&str>, body: &Value) -> Result<reqwest::Response, Failure> {
        let endpoint = self.endpoint().await.map_err(Failure::Other)?;
        let mut request = self
            .http
            .post(&endpoint.url)
            .bearer_auth(&endpoint.token)
            .header("accept", "application/json, text/event-stream")
            .header("content-type", "application/json")
            .body(body.to_string())
            .timeout(CALL_TIMEOUT);
        if let Some(id) = session {
            request = request.header("mcp-session-id", id);
        }
        let response = request.send().await.map_err(|e| {
            let broken = !e.is_timeout();
            let error = anyhow!("O AI Memory não respondeu: {e}");
            if broken { Failure::Broken(error) } else { Failure::Other(error) }
        })?;
        match response.status() {
            s if s.is_success() => Ok(response),
            s @ (StatusCode::NOT_FOUND | StatusCode::BAD_REQUEST) => {
                Err(Failure::Broken(anyhow!("O AI Memory perdeu a sessão ({s})")))
            }
            s => Err(Failure::Other(anyhow!("O AI Memory recusou o pedido ({s})"))),
        }
    }

    async fn rpc(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value, Failure> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let body = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let response = self.post(session, &body).await?;
        read_reply(response, id).await.map_err(Failure::Other)
    }

    async fn open(&self) -> Result<Option<String>, Failure> {
        let mut session = self.session.lock().await;
        if let Some(id) = &*session {
            return Ok(id.clone());
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let hello = json!({ "jsonrpc": "2.0", "id": id, "method": "initialize", "params": {
            "protocolVersion": "2025-03-26", "capabilities": {},
            "clientInfo": { "name": "vesta", "version": env!("CARGO_PKG_VERSION") } } });
        let response = self.post(None, &hello).await?;
        let mcp = response.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()).map(str::to_owned);
        read_reply(response, id).await.map_err(Failure::Other)?;
        self.post(mcp.as_deref(), &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .await?;
        *session = Some(mcp.clone());
        Ok(mcp)
    }

    async fn try_tool(&self, name: &str, args: &Value) -> Result<Value, Failure> {
        let session = self.open().await?;
        self.rpc(session.as_deref(), "tools/call", json!({ "name": name, "arguments": args })).await
    }

    /// Chama uma ferramenta e devolve o texto. Uma conexão quebrada é reaberta uma vez.
    pub async fn call(&self, name: &str, args: Value) -> Result<String> {
        let mut outcome = self.try_tool(name, &args).await;
        if matches!(outcome, Err(Failure::Broken(_))) {
            *self.session.lock().await = None;
            self.server.forget_adopted().await;
            outcome = self.try_tool(name, &args).await;
        }
        let result = outcome.map_err(|(Failure::Broken(e) | Failure::Other(e))| e)?;
        let texts = result["content"].as_array().map(Vec::as_slice).unwrap_or_default();
        let text: Vec<&str> = texts.iter().filter_map(|c| c["text"].as_str()).collect();
        let text = text.join("\n");
        if result["isError"] == true {
            bail!("{}", if text.is_empty() { "Falha no AI Memory" } else { &text });
        }
        if let Some(failure) = payload_error(&text) {
            bail!("{failure}");
        }
        Ok(text)
    }

    /// Um projeto novo não tem wiki, e as buscas falham até a primeira página existir.
    pub async fn ensure_project(&self, scope: &Value) -> Result<()> {
        let key = scope["project"].as_str().unwrap_or_default().to_owned();
        if self.ensured.lock().unwrap_or_else(|p| p.into_inner()).contains(&key) {
            return Ok(());
        }
        if let Err(e) = self.call("memory_status", scope.clone()).await {
            if !e.to_string().contains("not found in workspace") {
                return Err(e);
            }
            let mut page = scope.clone();
            page["path"] = json!("vesta/space.md");
            page["body"] = json!("# Espaço de trabalho\n\nEspaço de memória criado pelo VeSTA.");
            self.call("memory_write_page", page).await?;
        }
        self.ensured.lock().unwrap_or_else(|p| p.into_inner()).insert(key);
        Ok(())
    }

    /// Uma ferramenta que lê o projeto: se o servidor não o conhece (mais), cria e tenta de novo.
    pub async fn call_in_project(&self, name: &str, args: Value) -> Result<String> {
        match self.call(name, args.clone()).await {
            Err(e) if e.to_string().contains("not found in workspace") => {
                let scope = json!({ "workspace": args["workspace"], "project": args["project"] });
                let key = scope["project"].as_str().unwrap_or_default();
                self.ensured.lock().unwrap_or_else(|p| p.into_inner()).remove(key);
                self.ensure_project(&scope).await?;
                self.call(name, args).await
            }
            outcome => outcome,
        }
    }

    /// Entrega eventos em ordem; só dá certo se o servidor aceitar todos.
    pub async fn batch(&self, events: &[HookEvent<'_>]) -> Result<Value> {
        let items: Vec<Value> = events.iter().map(batch_item).collect();
        let request = self.route(reqwest::Method::POST, "/hook/batch").await?;
        let response = request
            .header("content-type", "application/json")
            .body(serde_json::to_string(&items)?)
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .context("O AI Memory não recebeu os eventos")?;
        let status = response.status();
        let reply: Value = serde_json::from_str(&response.text().await?).unwrap_or_default();
        if let Some(accepted) = reply["accepted"].as_u64()
            && accepted < events.len() as u64
        {
            bail!("O AI Memory aceitou só {accepted} de {} eventos", events.len());
        }
        if !status.is_success() {
            bail!("O AI Memory recusou os eventos ({status})");
        }
        Ok(reply)
    }

    /// As entradas do perfil como o servidor as devolve.
    pub async fn profile(&self) -> Result<Vec<Value>> {
        let request = self.route(reqwest::Method::GET, "/admin/profile/list").await?;
        let response = request.timeout(Duration::from_secs(8)).send().await?;
        if !response.status().is_success() {
            bail!("O AI Memory não listou o perfil ({})", response.status());
        }
        let body: Value = serde_json::from_str(&response.text().await?)?;
        Ok(body["entries"].as_array().cloned().unwrap_or_default())
    }

    /// A resposta da IA só chega à memória pelo binário, que a limpa e corta em 2 KB antes de enviar.
    pub async fn stop_with_answer(&self, provider: Provider, payload: &Value) -> Result<()> {
        let endpoint = self.endpoint().await?;
        let mut child = vesta_proc::command(&self.server.exe)
            .arg("--data-dir")
            .arg(&self.server.dir)
            .args(["hook", "--event", "stop", "--agent", agent_name(provider), "--capture-assistant"])
            .args(["--server-url", endpoint.url.trim_end_matches("/mcp")])
            .env("AI_MEMORY_AUTH_TOKEN", &endpoint.token)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let mut input = child.stdin.take().context("Sem entrada para o gancho")?;
        // O gancho pode sair antes de ler (token ruim): o código de saída conta a história.
        let _ = input.write_all(payload.to_string().as_bytes()).await;
        drop(input);
        let output = tokio::time::timeout(Duration::from_secs(15), child.wait_with_output())
            .await
            .context("O gancho stop demorou demais")??;
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            bail!("{}", error.trim().lines().last().unwrap_or("O gancho stop falhou"));
        }
        Ok(())
    }
}

/// A resposta JSON-RPC, venha como JSON puro ou num fluxo SSE (que pode não fechar).
async fn read_reply(mut response: reqwest::Response, id: u64) -> Result<Value> {
    let sse = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/event-stream"));
    let mut bytes = Vec::new();
    let mut reply = None;
    while let Some(chunk) = response.chunk().await? {
        bytes.extend_from_slice(&chunk);
        if sse {
            reply = String::from_utf8_lossy(&bytes)
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line.strip_prefix("data:")?.trim()).ok())
                .find(|message| message["id"] == id);
            if reply.is_some() {
                break;
            }
        }
    }
    let mut reply = match reply {
        Some(reply) => reply,
        None => serde_json::from_slice(&bytes).context("Resposta ilegível do AI Memory")?,
    };
    if let Some(error) = reply.get("error") {
        bail!("{}", error["message"].as_str().unwrap_or("Falha no AI Memory"));
    }
    Ok(reply["result"].take())
}
