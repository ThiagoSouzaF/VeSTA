//! O programa do Tailscale: situação e `tailscale serve` (HTTPS dentro da tailnet). O VeSTA só mexe na publicação
//! que aponta para ele mesmo.

use std::{net::Ipv4Addr, path::PathBuf, sync::Arc, time::Duration};

use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use vesta_contract::remote::{ServeState, TailscaleStatus};

use crate::net::is_tailscale_ip;

const QUICK: Duration = Duration::from_secs(6);
const SLOW: Duration = Duration::from_secs(20);

pub type Fake = Arc<dyn Fn(&[&str]) -> Result<String> + Send + Sync>;

#[derive(Clone, Default)]
pub enum Cli {
    /// O instalado neste computador, se houver.
    #[default]
    System,
    /// Para testes: nada é executado.
    Fake(Fake),
}

/// O caminho oficial primeiro; o `PATH` só em último caso, para um `tailscale.exe` plantado não passar na frente.
fn find() -> Option<PathBuf> {
    let official = ["ProgramFiles", "ProgramW6432"]
        .iter()
        .filter_map(std::env::var_os)
        .chain([r"C:\Program Files".into()])
        .map(|dir| PathBuf::from(dir).join("Tailscale"));
    let path = std::env::var_os("PATH").unwrap_or_default();
    official
        .chain(std::env::split_paths(&path).filter(|dir| dir.is_absolute()))
        .map(|dir| dir.join("tailscale.exe"))
        .find(|file| file.is_file())
}

impl Cli {
    /// `None`: não há Tailscale.
    async fn run(&self, args: &[&str], limit: Duration) -> Option<Result<String>> {
        match self {
            Self::Fake(fake) => Some(fake(args)),
            Self::System => Some(execute(find()?, args, limit).await),
        }
    }

    pub async fn status(&self, port: u16) -> TailscaleStatus {
        let mut status = TailscaleStatus::default();
        let json = match self.run(&["status", "--json"], QUICK).await {
            None => return status,
            Some(json) => json.and_then(|j| Ok(serde_json::from_str::<Value>(&j)?)),
        };
        status.installed = true;
        let json = match json {
            Ok(json) => json,
            Err(e) => {
                status.error = e.to_string();
                return status;
            }
        };
        status.running = json["BackendState"] == "Running";
        status.dns_name = json["Self"]["DNSName"].as_str().unwrap_or_default().trim_end_matches('.').into();
        if !status.running {
            return status;
        }
        status.ip = first_ip(json["Self"]["TailscaleIPs"].as_array().or(json["TailscaleIPs"].as_array()));
        if status.ip.is_none()
            && let Some(Ok(text)) = self.run(&["ip", "-4"], QUICK).await
        {
            status.ip = first_ip(Some(&text.lines().map(|l| Value::from(l.trim())).collect()));
        }
        if let Some(Ok(serve)) = self.run(&["serve", "status", "--json"], QUICK).await {
            let (state, url) = inspect(&serve, port);
            (status.serve, status.https_url) = (state, url);
            if funnel(&serve) {
                status.https_url = None;
                status.error = FUNNEL.into();
            }
        }
        status
    }

    async fn serve_status(&self) -> Result<String> {
        self.run(&["serve", "status", "--json"], QUICK)
            .await
            .ok_or_else(|| anyhow!("Tailscale não encontrado"))?
    }

    /// Publica a porta com HTTPS, a não ser que a 443 já sirva outra coisa. Devolve se publicou agora.
    pub async fn serve(&self, port: u16) -> Result<bool> {
        let current = self.serve_status().await?;
        if funnel(&current) {
            bail!(FUNNEL);
        }
        match inspect(&current, port).0 {
            ServeState::Foreign => bail!(
                "A porta 443 do seu Tailscale já está em uso por outra publicação (\"tailscale serve\"). O VeSTA não \
                 vai alterá-la. Para usar HTTPS aqui, desfaça a outra publicação ou use o endereço do Tailscale sem \
                 HTTPS."
            ),
            ServeState::Ours => Ok(false),
            ServeState::Free => {
                let target = format!("http://127.0.0.1:{port}");
                let args = ["serve", "--bg", "--https=443", target.as_str()];
                self.run(&args, SLOW).await.ok_or_else(|| anyhow!("Tailscale não encontrado"))??;
                Ok(true)
            }
        }
    }

    /// Desfaz só o que aponta para a nossa porta.
    pub async fn unserve(&self, port: u16) -> Result<()> {
        if inspect(&self.serve_status().await?, port).0 == ServeState::Ours {
            let args = ["serve", "--https=443", "off"];
            self.run(&args, SLOW).await.ok_or_else(|| anyhow!("Tailscale não encontrado"))??;
        }
        Ok(())
    }
}

const FUNNEL: &str = "O \"tailscale funnel\" está ligado na porta 443 e exporia o VeSTA à internet. Desligue-o antes \
                      de usar HTTPS aqui.";

async fn execute(exe: PathBuf, args: &[&str], limit: Duration) -> Result<String> {
    let child = vesta_proc::command(exe).args(args).kill_on_drop(true).spawn()?;
    let output = tokio::time::timeout(limit, child.wait_with_output())
        .await
        .map_err(|_| anyhow!("O Tailscale demorou para responder"))??;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        bail!("{}", error.trim().lines().next().unwrap_or("O Tailscale saiu com erro"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn first_ip(list: Option<&Vec<Value>>) -> Option<String> {
    let ips = list?.iter().filter_map(|v| v.as_str()?.parse::<Ipv4Addr>().ok());
    ips.into_iter().find(|ip| is_tailscale_ip(*ip)).map(|ip| ip.to_string())
}

/// Algo na 443 está aberto para a internet.
fn funnel(json: &str) -> bool {
    let json: Value = serde_json::from_str(json).unwrap_or_default();
    json["AllowFunnel"]
        .as_object()
        .is_some_and(|map| map.iter().any(|(k, v)| k.ends_with(":443") && v == true))
}

/// Quem tem a 443, e o endereço quando é o VeSTA. O que não der para ler é de outra pessoa.
pub fn inspect(json: &str, port: u16) -> (ServeState, Option<String>) {
    let json = if json.trim().is_empty() { "{}" } else { json };
    let Ok(json) = serde_json::from_str::<Value>(json) else { return (ServeState::Foreign, None) };
    if !json.is_object() {
        return (ServeState::Foreign, None);
    }
    let targets = ["127.0.0.1", "localhost"].map(|h| format!("http://{h}:{port}"));
    let ours = |handler: &Value| {
        let proxy = handler["Proxy"].as_str().unwrap_or_default();
        targets.iter().any(|t| proxy.trim_end_matches('/') == t)
    };
    let mut url = None;
    let mut foreign = json["TCP"]["443"]["TCPForward"].as_str().is_some_and(|f| !f.is_empty());
    for (host, web) in json["Web"].as_object().into_iter().flatten() {
        let Some(name) = host.strip_suffix(":443") else { continue };
        let Some(handlers) = web["Handlers"].as_object().filter(|h| !h.is_empty()) else { continue };
        if handlers.values().all(ours) {
            url = Some(format!("https://{name}"));
        } else {
            foreign = true;
        }
    }
    match url {
        _ if foreign => (ServeState::Foreign, None),
        Some(url) => (ServeState::Ours, Some(url)),
        None => (ServeState::Free, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn published(proxy: &str) -> String {
        format!(r#"{{"Web":{{"pc.t.ts.net:443":{{"Handlers":{{"/":{{"Proxy":"{proxy}"}}}}}}}}}}"#)
    }

    fn fake(serve: String) -> (Cli, Arc<Mutex<Vec<String>>>) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let log = calls.clone();
        let cli = Cli::Fake(Arc::new(move |args: &[&str]| {
            log.lock().unwrap().push(args.join(" "));
            Ok(serve.clone())
        }));
        (cli, calls)
    }

    #[test]
    fn only_our_own_publication_is_recognised() {
        assert_eq!(inspect("", 47900).0, ServeState::Free);
        let ours = inspect(&published("http://127.0.0.1:47900"), 47900);
        assert_eq!(ours, (ServeState::Ours, Some("https://pc.t.ts.net".into())));
        for other in ["http://127.0.0.1:3000", "http://10.0.0.1:47900", "http://127.0.0.1:47900/x"] {
            assert_eq!(inspect(&published(other), 47900).0, ServeState::Foreign, "{other}");
        }
        assert_eq!(inspect("não é json", 47900).0, ServeState::Foreign);
        assert_eq!(inspect(r#"{"TCP":{"443":{"TCPForward":"x:1"}}}"#, 47900).0, ServeState::Foreign);
    }

    #[tokio::test]
    async fn someone_elses_publication_is_never_changed() {
        let (cli, calls) = fake(published("http://127.0.0.1:3000"));
        assert!(cli.serve(47900).await.unwrap_err().to_string().contains("443"));
        cli.unserve(47900).await.unwrap();
        assert_eq!(*calls.lock().unwrap(), ["serve status --json"; 2]);

        let (cli, calls) = fake(published("http://127.0.0.1:47900"));
        assert!(!cli.serve(47900).await.unwrap());
        cli.unserve(47900).await.unwrap();
        assert_eq!(calls.lock().unwrap().last().unwrap(), "serve --https=443 off");

        let (cli, calls) = fake("{}".into());
        assert!(cli.serve(47900).await.unwrap());
        assert_eq!(calls.lock().unwrap().last().unwrap(), "serve --bg --https=443 http://127.0.0.1:47900");
    }

    #[tokio::test]
    async fn funnel_would_expose_to_the_internet_and_is_refused() {
        let (cli, calls) = fake(r#"{"AllowFunnel":{"pc.t.ts.net:443":true}}"#.into());
        assert!(cli.serve(47900).await.unwrap_err().to_string().contains("funnel"));
        assert_eq!(calls.lock().unwrap().len(), 1);
    }
}
