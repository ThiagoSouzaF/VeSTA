//! Restaurar um backup: confere o que há nele, pede a senha se precisar e reinicia o VeSTA.

use std::path::PathBuf;

use gpui_kit::{component::input::Input, *};
use vesta_contract::backup::{InspectBackup, Inspection, Manifest, Restore, RestoreBackup};

use super::{backup::Backup, line};
use crate::{
    bridge::{ask, notify},
    format::{plural, when},
    kit::{button, confirm, hud},
    theme::ActiveInk,
};

/// O backup que a pessoa escolheu e ainda espera a senha.
pub struct Locked {
    file: PathBuf,
    wrong: bool,
}

impl Backup {
    pub(super) fn choose_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Restaurar".into()),
        };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = chosen.await
                && let Some(file) = paths.pop()
            {
                let _ = this.update_in(cx, |this, window, cx| this.inspect(file, None, window, cx));
            }
        })
        .detach();
    }

    /// Lê o backup antes de mexer em qualquer coisa, para a pessoa ver o que vai voltar.
    pub(super) fn inspect(
        &mut self,
        file: PathBuf,
        password: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let request = InspectBackup { file: file.clone(), password: password.clone() };
        let reply = crate::bridge::request(request, cx);
        cx.spawn_in(window, async move |this, cx| {
            let reply = reply.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match reply {
                    Ok(Inspection::Ready(manifest)) => {
                        this.locked = None;
                        this.confirm_restore(file, password, &manifest, window, cx);
                    }
                    Ok(Inspection::NeedsPassword { wrong }) => this.locked = Some(Locked { file, wrong }),
                    Err(error) => notify(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm_restore(
        &mut self,
        file: PathBuf,
        password: Option<String>,
        manifest: &Manifest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chats = plural(manifest.counts.chats, "conversa", "conversas");
        let detail = format!(
            "Feito em {}, com {chats}. O que há hoje no VeSTA é trocado pelo backup; antes, uma cópia é guardada. O \
             VeSTA reinicia no fim.",
            when(manifest.created_at)
        );
        let this = cx.entity();
        confirm("Restaurar este backup?", &detail, "Restaurar", window, cx, move |cx| {
            this.update(cx, |_, cx| {
                ask(RestoreBackup { file, password }, cx, |_, restore, cx| match restore {
                    Restore::Staged { .. } => cx.restart(),
                    Restore::NeedsPassword { .. } => notify("A senha deste backup mudou. Tente de novo.", cx),
                });
            });
        });
    }

    pub(super) fn password_line(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let locked = self.locked.as_ref()?;
        let text = match locked.wrong {
            true => "Senha incorreta. Tente de novo.",
            false => "Este backup está protegido por senha.",
        };
        let file = locked.file.clone();
        let open =
            button("unlock", "Continuar", true, cx).on_click(cx.listener(move |this, _, window, cx| {
                let password = this.password.read(cx).value().to_string();
                this.password.update(cx, |input, cx| input.set_value("", window, cx));
                this.inspect(file.clone(), Some(password), window, cx);
            }));
        let cancel = button("lock-cancel", "Cancelar", false, cx).on_click(cx.listener(|this, _, _, cx| {
            this.locked = None;
            cx.notify();
        }));
        let input = div().w(px(240.)).child(Input::new(&self.password).id("backup-password"));
        Some(line(hud(text).text_color(cx.ink().ink)).child(input).child(open).child(cancel))
    }
}
