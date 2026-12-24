//! O ciclo de vida (ligar, desligar, fechar o app) e os pedidos da tela de Preferências.

use std::{
    io::Cursor,
    net::Ipv4Addr,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use tokio::sync::Mutex;
use vesta_contract::{now, remote::*};
use vesta_hub::Hub;
use vesta_store::Store;

use crate::{
    Core, Options,
    config::{bind_id, clean_name, valid_port},
    net,
    refusal::{clean, log},
    server::Running,
};

/// A situação do Tailscale vale por alguns segundos.
const CACHE: Duration = Duration::from_secs(4);
/// Fechar o app nunca fica preso no Tailscale.
const SHUTDOWN: Duration = Duration::from_secs(6);

#[derive(Default)]
struct State {
    running: Option<Running>,
    error: String,
    tailscale: Option<(Instant, TailscaleStatus)>,
}

struct Service {
    core: Arc<Core>,
    web: PathBuf,
    options: Options,
    /// Um só dono do ciclo de vida por vez.
    state: Mutex<State>,
}

pub fn mount(hub: &Hub, store: &Store, web: PathBuf, options: Options) -> Result<()> {
    let core = Arc::new(Core::load(hub, store, options.times)?);
    let service = Arc::new(Service { core, web, options, state: Mutex::default() });

    macro_rules! serve {
        ($request:ty, $handler:expr) => {{
            let service = service.clone();
            hub.serve(move |request: $request| {
                let service = service.clone();
                async move { $handler(&service, request).await }
            });
        }};
    }
    serve!(GetRemoteStatus, async |s: &Service, _| Ok(s.status(&mut *s.state.lock().await).await));
    serve!(ConfigureRemote, async |s: &Service, r| s.configure(r).await);
    serve!(CreatePairing, async |s: &Service, _| s.pairing().await);
    serve!(RenameDevice, async |s: &Service, r: RenameDevice| {
        let found = s.core.update(|c| {
            let device = c.devices.iter_mut().find(|d| d.id == r.id)?;
            device.name = clean_name(&r.name);
            Some(())
        })?;
        found.context("Aparelho não encontrado")?;
        Ok(s.status(&mut *s.state.lock().await).await)
    });
    serve!(RevokeDevice, async |s: &Service, r: RevokeDevice| s.revoke(&r.0).await);
    serve!(SetRemoteHttps, async |s: &Service, r: SetRemoteHttps| s.https(r.0).await);
    serve!(RemoteApprovals, async |s: &Service, _| Ok(s.core.approvals.list()));
    serve!(AnswerApproval, async |s: &Service, r: AnswerApproval| s.core.approvals.answer(&r.id, r.allow));

    if service.core.config().enabled {
        let service = service.clone();
        hub.spawn(async move {
            let mut state = service.state.lock().await;
            service.start(&mut state).await;
            service.core.changed();
        });
    }
    hub.on_stop(move || async move {
        let mut state = service.state.lock().await;
        let closing = async {
            service.stop(&mut state).await;
            service.unpublish().await;
        };
        if tokio::time::timeout(SHUTDOWN, closing).await.is_err() {
            log("o controle remoto demorou a fechar");
        }
    });
    Ok(())
}

impl Service {
    fn port(&self, state: &State) -> u16 {
        state
            .running
            .as_ref()
            .and_then(|r| r.listening.first())
            .map_or_else(|| self.core.config().port, std::net::SocketAddr::port)
    }

    async fn tailscale(&self, state: &mut State, fresh: bool) -> TailscaleStatus {
        if !fresh
            && let Some((at, status)) = &state.tailscale
            && at.elapsed() < CACHE
        {
            return status.clone();
        }
        let status = self.options.tailscale.status(self.port(state)).await;
        state.tailscale = Some((Instant::now(), status.clone()));
        status
    }

    /// O escolhido, ou Tailscale quando há um.
    fn bind(&self, tailscale: &TailscaleStatus) -> RemoteBind {
        match self.core.config().bind {
            Some(id) if id == bind_id(RemoteBind::Tailscale) => RemoteBind::Tailscale,
            Some(_) => RemoteBind::Localhost,
            None if tailscale.ip.is_some() => RemoteBind::Tailscale,
            None => RemoteBind::Localhost,
        }
    }

    async fn start(&self, state: &mut State) {
        if state.running.is_some() || !self.core.config().enabled {
            return;
        }
        state.error.clear();
        let tailscale = self.tailscale(state, true).await;
        let ip = tailscale.ip.as_deref().and_then(|ip| ip.parse::<Ipv4Addr>().ok());
        let started = match net::hosts(self.bind(&tailscale), ip) {
            Ok(hosts) => {
                let port = self.core.config().port;
                Running::start(self.core.clone(), self.web.clone(), self.options.times, &hosts, port).await
            }
            Err(why) => Err(anyhow!(why)),
        };
        match started {
            Ok(running) => state.running = Some(running),
            Err(e) => state.error = clean(&e.to_string()),
        }
    }

    async fn stop(&self, state: &mut State) {
        self.core.forget_codes();
        if let Some(running) = state.running.take() {
            running.stop().await;
        }
        self.core.approvals.refuse_all();
    }

    /// Desfaz o `tailscale serve` só se foi o VeSTA que fez. Falhar não impede o resto.
    async fn unpublish(&self) {
        let Some(port) = self.core.config().serve_owned_port else { return };
        let done = self.options.tailscale.unserve(port).await;
        let saved = done.and_then(|()| self.core.update(|c| c.serve_owned_port = None));
        if let Err(e) = saved {
            log(&format!("não deu para desfazer o tailscale serve: {e:#}"));
        }
    }

    async fn status(&self, state: &mut State) -> RemoteStatus {
        let mut tailscale = self.tailscale(state, false).await;
        let config = self.core.config();
        tailscale.serve_owned = config.serve_owned_port.is_some();
        let listening = state.running.iter().flat_map(|r| &r.listening);
        RemoteStatus {
            enabled: config.enabled,
            running: state.running.is_some(),
            error: state.error.clone(),
            bind: self.bind(&tailscale),
            bind_is_default: config.bind.is_none(),
            port: config.port,
            listening: listening.map(|a| format!("http://{a}")).collect(),
            clients: state.running.as_ref().map_or(0, |r| r.server.clients.len()),
            devices: config.view(now()),
            tailscale,
            notice: config.notice,
            activity: self.core.activity(),
        }
    }

    async fn configure(&self, change: ConfigureRemote) -> Result<RemoteStatus> {
        if change.port.is_some_and(|p| !valid_port(p)) {
            bail!("Porta inválida (use 1024 a 65535)");
        }
        let mut state = self.state.lock().await;
        let old = self.core.config();
        let moved = change.port.is_some_and(|p| p != old.port);
        // A publicação aponta para a porta antiga, ou o acesso está sendo desligado.
        if moved || (change.enabled == Some(false) && old.enabled) {
            self.unpublish().await;
        }
        self.core.update(|c| {
            // Qualquer mudança da pessoa dispensa o aviso.
            c.notice.clear();
            c.bind = change.bind.map(bind_id).or(c.bind);
            c.port = change.port.unwrap_or(c.port);
            c.enabled = change.enabled.unwrap_or(c.enabled);
        })?;
        self.stop(&mut state).await;
        state.tailscale = None;
        self.start(&mut state).await;
        self.core.changed();
        Ok(self.status(&mut state).await)
    }

    async fn revoke(&self, id: &str) -> Result<RemoteStatus> {
        let found = self.core.update(|c| {
            let before = c.devices.len();
            c.devices.retain(|d| d.id != id);
            c.devices.len() < before
        })?;
        if !found {
            bail!("Aparelho não encontrado");
        }
        let mut state = self.state.lock().await;
        if let Some(running) = &state.running {
            running.server.clients.close_device(id, 4403);
        }
        self.core.changed();
        Ok(self.status(&mut state).await)
    }

    async fn pairing(&self) -> Result<Pairing> {
        let mut state = self.state.lock().await;
        let tailscale = self.tailscale(&mut state, false).await;
        let running =
            state.running.as_ref().context("Ligue o controle remoto antes de parear um aparelho")?;
        let first = running.listening.first().context("O controle remoto não está escutando")?;
        let base = tailscale.https_url.unwrap_or_else(|| format!("http://{first}"));
        let (code, expires_at) = self.core.create_code();
        let url = format!("{base}/#pair={code}");
        let secure = base.starts_with("https:");
        Ok(Pairing { qr_png: qr_png(&url)?, code, url, expires_at, secure })
    }

    async fn https(&self, enable: bool) -> Result<RemoteStatus> {
        let mut state = self.state.lock().await;
        if state.running.is_none() {
            bail!("Ligue o controle remoto primeiro");
        }
        let tailscale = self.tailscale(&mut state, true).await;
        if !tailscale.installed {
            bail!("Tailscale não encontrado. Instale em tailscale.com/download.");
        }
        if !tailscale.running {
            bail!("Entre na sua conta do Tailscale primeiro.");
        }
        let port = self.port(&state);
        if enable {
            if self.options.tailscale.serve(port).await? {
                self.core.update(|c| c.serve_owned_port = Some(port))?;
            }
        } else if let Some(owned) = self.core.config().serve_owned_port {
            self.options.tailscale.unserve(owned).await?;
            self.core.update(|c| c.serve_owned_port = None)?;
        } else if tailscale.serve != ServeState::Free {
            bail!(
                "Esta publicação HTTPS não foi criada pelo VeSTA. Para desfazê-la, use o próprio Tailscale."
            );
        }
        state.tailscale = None;
        Ok(self.status(&mut state).await)
    }
}

/// Preto no branco, com margem, para a câmera ler em qualquer tema.
fn qr_png(text: &str) -> Result<Vec<u8>> {
    const SCALE: u32 = 6;
    const MARGIN: u32 = 2;
    let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::M)
        .context("Não deu para gerar o QR code")?;
    let width = code.width() as u32;
    let colors = code.to_colors();
    let side = (width + 2 * MARGIN) * SCALE;
    let image = image::GrayImage::from_fn(side, side, |x, y| {
        let module = |p: u32| (p / SCALE).checked_sub(MARGIN).filter(|m| *m < width);
        let dark = matches!((module(x), module(y)), (Some(x), Some(y))
            if colors[(y * width + x) as usize] == qrcode::Color::Dark);
        image::Luma([if dark { 0 } else { 255 }])
    });
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png)?;
    Ok(png.into_inner())
}
