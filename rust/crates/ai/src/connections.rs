//! Quais IAs estão instaladas neste computador, em que versão, com quais modelos e se estão conectadas.

use std::{fs, path::Path, sync::Arc, time::Duration};

use anyhow::{Result, anyhow, bail};
use futures::future::{BoxFuture, FutureExt, join_all};
use serde_json::Value;
use tokio::sync::Mutex;
use vesta_contract::{
    Event,
    ai::{Connection, Connections, OpenAiTerminal, Provider},
    event::Domain,
    usage::{RecordRateLimit, RefreshLimits},
};
use vesta_hub::Hub;
use vesta_proc::Job;

use crate::{
    command::drael,
    limits::codex_rate_limits,
    locate::{home, locate},
    session::Turn,
};

const CLAUDE_MODELS: [&str; 4] =
    ["claude-fable-5-2", "claude-opus-5-6", "claude-sonnet-5-6", "claude-haiku-5-5"];

/// Roda um programa até o fim e devolve o que ele escreveu.
async fn output(exe: &Path, args: &[&str]) -> Result<String> {
    let child = vesta_proc::command(exe).args(args).kill_on_drop(true).spawn()?;
    let job = Job::of(&child).ok();
    let Ok(output) = tokio::time::timeout(Duration::from_secs(20), child.wait_with_output()).await else {
        if let Some(job) = job {
            job.kill();
        }
        bail!("O programa demorou para responder");
    };
    let output = output?;
    if !output.status.success() {
        return Err(anyhow!("O programa saiu com erro"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// O Codex guarda a lista oficial de modelos (com a visibilidade) no cache dele.
fn codex_models(cache: &str) -> Vec<String> {
    let cache: Value = serde_json::from_str(cache).unwrap_or_default();
    let visible = cache["models"].as_array().into_iter().flatten().filter(|m| m["visibility"] != "hide");
    visible.filter_map(|m| m["slug"].as_str().filter(|s| !s.is_empty()).map(Into::into)).collect()
}

/// As linhas `provedor/modelo` de `opencode models`.
fn opencode_models(text: &str) -> Vec<String> {
    let is_model = |line: &&str| {
        line.split_once('/').is_some_and(|(provider, model)| {
            let word = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
            !provider.is_empty() && !model.is_empty() && provider.chars().all(word)
        })
    };
    text.lines().map(str::trim_end).filter(is_model).map(Into::into).collect()
}

async fn find(provider: Provider) -> Connection {
    let exe = locate(provider);
    let mut found = Connection { provider, ..Default::default() };
    match provider {
        Provider::Claude => found.models = CLAUDE_MODELS.map(String::from).to_vec(),
        Provider::Codex => {
            let cache = fs::read_to_string(home().join(r".codex\models_cache.json"));
            found.models = codex_models(&cache.unwrap_or_default());
        }
        Provider::Drael => {
            found.models = vec!["drael-v1".into()];
            found.signed_in = Some(drael::key().is_some());
        }
        Provider::OpenCode => {}
    }
    let Some(exe) = exe else { return found };
    found.exe = Some(exe.to_string_lossy().into_owned());
    let script = drael::script(&exe.to_string_lossy());
    let version: &[&str] = match provider {
        Provider::Drael => &[&script, "--version"],
        _ => &["--version"],
    };
    let Ok(version) = output(&exe, version).await else { return found };
    found.version = version.trim().lines().next().unwrap_or("").into();
    match provider {
        Provider::Codex => found.signed_in = output(&exe, &["login", "status"]).await.ok().map(|_| true),
        Provider::Claude => {
            let status = output(&exe, &["auth", "status"]).await.ok();
            let status: Option<Value> = status.and_then(|s| serde_json::from_str(&s).ok());
            found.signed_in = status.map(|s| s["loggedIn"] == true);
        }
        Provider::OpenCode => {
            found.models = output(&exe, &["models"]).await.map(|t| opencode_models(&t)).unwrap_or_default();
        }
        Provider::Drael => {}
    }
    found
}

/// Procura todas as IAs ao mesmo tempo.
pub async fn connections() -> Vec<Connection> {
    join_all(Provider::ALL.map(find)).await
}

pub fn mount(hub: &Hub) {
    mount_with(hub, || connections().boxed());
    let h = hub.clone();
    hub.serve(move |_: RefreshLimits| {
        let hub = h.clone();
        async move { refresh_limits(&hub).await }
    });
    hub.serve(async |OpenAiTerminal(provider)| {
        crate::terminal(&Turn { provider, cwd: home(), ..Default::default() })
    });
}

/// Sem o Codex não há o que ler.
async fn refresh_limits(hub: &Hub) -> Result<()> {
    if locate(Provider::Codex).is_none() {
        return Ok(());
    }
    let (windows, plan_type) = codex_rate_limits().await?;
    hub.ask(RecordRateLimit { provider: Provider::Codex, windows, plan_type, replace: true }).await
}

fn mount_with(hub: &Hub, search: impl Fn() -> BoxFuture<'static, Vec<Connection>> + Send + Sync + 'static) {
    let cache: Arc<Mutex<Option<Vec<Connection>>>> = Arc::default();
    let search = Arc::new(search);
    let events = hub.clone();
    hub.serve(move |Connections { refresh }| {
        let (cache, search, events) = (cache.clone(), search.clone(), events.clone());
        async move {
            // O cadeado junta pedidos simultâneos numa busca só.
            let mut cache = cache.lock().await;
            if let Some(found) = cache.as_ref().filter(|_| !refresh) {
                return Ok(found.clone());
            }
            let found = search().await;
            *cache = Some(found.clone());
            if refresh {
                events.emit(Event::Changed(Domain::Connections));
            }
            Ok(found)
        }
    });
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn model_lists_keep_only_real_models() {
        let cache = r#"{"models":[{"slug":"a"},{"slug":"b","visibility":"hide"},{"slug":""}]}"#;
        assert_eq!(codex_models(cache), ["a"]);
        assert_eq!(
            opencode_models("aviso: x\r\nopenai/gpt\r\n/sem\r\ndrael/drael-v1\n"),
            ["openai/gpt", "drael/drael-v1"]
        );
    }

    #[tokio::test]
    async fn the_last_search_is_reused_until_a_refresh() {
        let hub = Hub::new(tokio::runtime::Handle::current());
        let mut events = hub.listen();
        let searches = Arc::new(AtomicUsize::new(0));
        let count = searches.clone();
        mount_with(&hub, move || {
            count.fetch_add(1, Ordering::SeqCst);
            async { vec![Connection::default()] }.boxed()
        });
        for _ in 0..2 {
            assert_eq!(hub.ask(Connections { refresh: false }).await.unwrap().len(), 1);
        }
        assert_eq!(searches.load(Ordering::SeqCst), 1);
        assert!(events.try_recv().is_err());
        hub.ask(Connections { refresh: true }).await.unwrap();
        assert_eq!(searches.load(Ordering::SeqCst), 2);
        assert!(matches!(events.try_recv(), Ok(Event::Changed(Domain::Connections))));
    }
}
