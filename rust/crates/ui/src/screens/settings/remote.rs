//! O VeSTA pelo celular: ligar, parear um aparelho e tirar o acesso dele.

use std::{sync::Arc, time::Duration};

use gpui_kit::{
    component::{
        Disableable,
        input::{Input, InputEvent, InputState},
        switch::Switch,
    },
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{Event, event::Domain, now, remote::*};

use super::{line, row, section};
use crate::{
    bridge::{ask, listen, notify},
    format::when,
    kit::{button, confirm, hud, segmented, warning},
    theme::{ActiveInk, MONO},
};

const BINDS: [(RemoteBind, &str); 2] =
    [(RemoteBind::Tailscale, "Tailscale"), (RemoteBind::Localhost, "Só este computador")];
const RISK: &str = "Quem estiver pareado controla as IAs deste computador, que podem alterar arquivos e rodar \
                    comandos. Pareie só aparelhos seus.";
const DOWNLOAD: &str = "https://tailscale.com/download";

pub struct Remote {
    status: Option<RemoteStatus>,
    pairing: Option<Shown>,
    port: Entity<InputState>,
    /// O aparelho que está ganhando outro nome.
    renaming: Option<(String, Entity<InputState>, Subscription)>,
}

/// O código na tela, com o relógio que mostra quanto falta.
struct Shown {
    pairing: Pairing,
    qr: Arc<Image>,
    _tick: Task<()>,
}

impl Remote {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        listen(cx, |this, event, cx| {
            if matches!(event, Event::Changed(Domain::Remote)) {
                this.load(cx);
            }
        });
        let port = cx.new(|cx| InputState::new(window, cx));
        cx.spawn_in(window, {
            let status = crate::bridge::request(GetRemoteStatus, cx);
            async move |this, cx| {
                let Ok(status) = status.await else { return };
                let _ = this.update_in(cx, |this, window, cx| {
                    this.port.update(cx, |p, cx| p.set_value(status.port.to_string(), window, cx));
                    this.show(status, cx);
                });
            }
        })
        .detach();
        Self { status: None, pairing: None, port, renaming: None }
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        ask(GetRemoteStatus, cx, Self::show);
    }

    fn show(&mut self, status: RemoteStatus, cx: &mut Context<Self>) {
        self.status = Some(status);
        cx.notify();
    }

    fn save_port(&mut self, cx: &mut Context<Self>) {
        match self.port.read(cx).value().trim().parse() {
            Ok(port) if port >= 1024 => {
                ask(ConfigureRemote { port: Some(port), ..Default::default() }, cx, Self::show)
            }
            _ => notify("Use uma porta entre 1024 e 65535.", cx),
        }
    }

    fn pair(&mut self, cx: &mut Context<Self>) {
        ask(CreatePairing, cx, |this, pairing, cx| {
            let tick = cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            });
            let qr = Arc::new(Image::from_bytes(ImageFormat::Png, pairing.qr_png.clone()));
            this.pairing = Some(Shown { pairing, qr, _tick: tick });
            cx.notify();
        });
    }

    fn rename(&mut self, device: &RemoteDevice, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(device.name.clone()));
        input.update(cx, |input, cx| input.focus(window, cx));
        let watch = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur)
                && let Some((id, input, _)) = this.renaming.take()
            {
                let name = input.read(cx).value().trim().to_owned();
                if !name.is_empty() {
                    ask(RenameDevice { id, name }, cx, Self::show);
                }
                cx.notify();
            }
        });
        self.renaming = Some((device.id.clone(), input, watch));
        cx.notify();
    }

    fn device(&self, device: &RemoteDevice, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let id = |what: &str| SharedString::from(format!("{what}-{}", device.id));
        let renaming = self.renaming.as_ref().filter(|(id, ..)| *id == device.id);
        let name = match renaming {
            Some((_, input, _)) => Input::new(input).into_any_element(),
            None => div().text_color(ink.ink).child(device.name.clone()).into_any_element(),
        };
        let expired = if device.expired { " · expirado, pareie de novo" } else { "" };
        let seen = format!("Último acesso: {}{expired}", when(device.last_seen_at));
        let (edited, revoked, this) = (device.clone(), device.clone(), cx.entity());
        let rename = button(id("rename"), "Renomear", false, cx)
            .on_click(cx.listener(move |this, _, window, cx| this.rename(&edited, window, cx)));
        let revoke = button(id("revoke"), "Tirar o acesso", false, cx).on_click(move |_, window, cx| {
            let (this, id) = (this.clone(), revoked.id.clone());
            let title = format!("Tirar o acesso de {}?", revoked.name);
            confirm(
                &title,
                "Para usar de novo, será preciso parear.",
                "Tirar o acesso",
                window,
                cx,
                move |cx| {
                    this.update(cx, |_, cx| ask(RevokeDevice(id), cx, Self::show));
                },
            );
        });
        line(div().flex_1().child(name).child(hud(seen).text_color(ink.faint))).child(rename).child(revoke)
    }

    fn code(&self, cx: &Context<Self>) -> Option<Div> {
        let Shown { pairing, qr, .. } = self.pairing.as_ref()?;
        let ink = cx.ink();
        let left = (pairing.expires_at - now()).max(0) / 1000;
        let close = button("pair-close", "Fechar", false, cx).on_click(cx.listener(|this, _, _, cx| {
            this.pairing = None;
            cx.notify();
        }));
        if left == 0 {
            return Some(line(div().flex_1().child("Este código expirou. Gere outro.")).child(close));
        }
        let url = pairing.url.clone();
        let copy = button("pair-copy", "Copiar link", false, cx).on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
            notify("Link copiado.", cx);
        });
        let text = format!(
            "Escaneie com a câmera do celular e autorize aqui no computador. Vale por {}:{:02} e uma vez só.",
            left / 60,
            left % 60
        );
        let about = div()
            .flex_1()
            .min_w(px(240.))
            .flex()
            .flex_col()
            .gap_3()
            .child(text)
            .child(div().font_family(MONO).text_xl().text_color(ink.ink).child(pairing.code.clone()))
            .child(div().flex().gap_2().child(copy).child(close));
        Some(line(img(qr.clone()).size(px(200.))).child(about))
    }

    /// Como chegar até aqui do celular. Só aparece enquanto falta algo.
    fn guide(&self, tailscale: &TailscaleStatus, cx: &Context<Self>) -> Option<Div> {
        let text = match (tailscale.installed, tailscale.running) {
            (true, true) => return None,
            (true, false) => {
                "O Tailscale está instalado, mas desconectado. Entre na sua conta para usar o celular."
            }
            _ => {
                "Para usar o celular, instale o Tailscale (grátis) nos dois aparelhos, com a mesma conta. Ele cria uma \
                 rede privada e criptografada entre eles."
            }
        };
        let get = (!tailscale.installed).then(|| {
            button("tailscale", "Baixar o Tailscale", false, cx).on_click(|_, _, cx| cx.open_url(DOWNLOAD))
        });
        Some(line(div().flex_1().text_sm().text_color(cx.ink().muted).child(text)).children(get))
    }

    fn https(&self, status: &RemoteStatus, cx: &Context<Self>) -> Option<Div> {
        let tailscale = &status.tailscale;
        if !tailscale.running || !status.running {
            return None;
        }
        let text = match tailscale.serve {
            ServeState::Foreign => {
                "Outro programa já usa o HTTPS do seu Tailscale. O VeSTA não mexe nele.".into()
            }
            ServeState::Ours => format!("Publicado em {}", tailscale.https_url.clone().unwrap_or_default()),
            ServeState::Free => "Precisa dele para instalar o app no celular e receber avisos.".to_owned(),
        };
        let on = tailscale.serve == ServeState::Ours;
        let switch = Switch::new("https")
            .checked(on)
            .disabled(tailscale.serve == ServeState::Foreign)
            .on_click(cx.listener(|_, on, _, cx| ask(SetRemoteHttps(*on), cx, Self::show)));
        Some(row("HTTPS pelo Tailscale", text, switch, cx))
    }
}

/// "Ligado em 100.1.2.3:4173 · 1 aparelho conectado".
fn state(status: &RemoteStatus) -> String {
    match (status.running, status.error.is_empty()) {
        (true, _) => {
            let clients = crate::format::plural(status.clients, "aparelho conectado", "aparelhos conectados");
            format!("Ligado em {} · {clients}", status.listening.join(" e "))
        }
        (false, false) => status.error.clone(),
        (false, true) => "Desligado. Nenhuma porta fica aberta.".into(),
    }
}

impl Render for Remote {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(status) = self.status.clone() else { return div() };
        let this = cx.entity();
        let enabled = Switch::new("remote").checked(status.enabled).on_click(cx.listener(|_, on, _, cx| {
            ask(ConfigureRemote { enabled: Some(*on), ..Default::default() }, cx, Self::show)
        }));
        let bind = segmented("bind", &BINDS, status.bind, cx, move |bind, _, cx| {
            this.update(cx, |_, cx| {
                ask(ConfigureRemote { bind: Some(bind), ..Default::default() }, cx, Self::show)
            })
        });
        let port =
            div().flex().gap_2().child(div().w(px(90.)).child(Input::new(&self.port).id("port"))).child(
                button("port-save", "Aplicar", false, cx)
                    .on_click(cx.listener(|this, _, _, cx| this.save_port(cx))),
            );
        let pair = button("pair", "Parear novo aparelho", true, cx)
            .on_click(cx.listener(|this, _, _, cx| this.pair(cx)));
        let notice = (!status.notice.is_empty()).then(|| line(warning(status.notice.clone(), cx)).pb_0());
        let (title, panel) = section("Celular", cx);
        let panel = panel
            .child(line(warning(RISK, cx)).pb_0())
            .children(notice)
            .children(self.guide(&status.tailscale, cx))
            .child(row("Usar o VeSTA pelo celular", state(&status), enabled, cx))
            .child(row("Quem consegue chegar aqui", "Nunca a rede local: ela não é criptografada.", bind, cx))
            .child(row("Porta", "Mude só se outro programa já usa esta.", port, cx))
            .children(self.https(&status, cx))
            .when(status.running, |d| d.child(line(pair)))
            .children(self.code(cx))
            .children(status.devices.iter().map(|d| self.device(d, cx)));
        div().child(title).child(panel)
    }
}
