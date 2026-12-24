//! O Google Drive: a chave de acesso é da própria pessoa, porque o VeSTA não tem servidor.

use gpui_kit::{component::switch::Switch, prelude::FluentBuilder, *};
use vesta_contract::backup::{
    BackupState, ConnectDrive, DisconnectDrive, DownloadBackup, DriveBackups, SetDriveClient,
};

use super::{backup::Backup, line, note, row, section};
use crate::{
    bridge::{ask, notify, request},
    format::{size, when},
    kit::{button, warning},
};

const STEPS: [(&str, &str); 5] = [
    ("1. Criar um projeto", "https://console.cloud.google.com/projectcreate"),
    ("2. Ativar a API do Drive", "https://console.cloud.google.com/apis/library/drive.googleapis.com"),
    ("3. Nome do app e público Externo", "https://console.cloud.google.com/auth/overview"),
    ("4. Publicar o app", "https://console.cloud.google.com/auth/audience"),
    ("5. Cliente “App para computador”", "https://console.cloud.google.com/auth/clients"),
];

impl Backup {
    pub(super) fn drive(&self, state: &BackupState, cx: &Context<Self>) -> Div {
        let (title, panel) = section("Google Drive", cx);
        let drive = &state.drive;
        let error =
            (!drive.error.is_empty()).then(|| div().p_4().pb_0().child(warning(drive.error.clone(), cx)));
        let content = match (drive.connected, drive.configured) {
            (true, _) => self.connected(state, cx),
            (false, true) => self.sign_in(drive.signing_in, cx),
            (false, false) => self.set_up(cx),
        };
        div().child(title).child(panel.children(error).child(content))
    }

    fn set_up(&self, cx: &Context<Self>) -> Div {
        let text = "O VeSTA envia os backups direto para o seu Drive e só enxerga os arquivos que ele mesmo criou. \
                    Para isso, crie uma vez a sua chave de acesso no Google Cloud, de graça. Faça os passos, baixe o \
                    JSON do cliente e escolha o arquivo aqui.";
        let steps = STEPS.into_iter().enumerate().map(|(i, (label, url))| {
            button(("drive-step", i), label, false, cx).on_click(move |_, _, cx| cx.open_url(url))
        });
        div().child(note(text, cx)).child(div().flex().flex_wrap().gap_2().p_4().children(steps)).child(
            line(
                button("drive-json", "Escolher o JSON do cliente", true, cx)
                    .on_click(cx.listener(|this, _, _, cx| this.choose_client(cx))),
            )
            .pt_0(),
        )
    }

    fn sign_in(&self, waiting: bool, cx: &Context<Self>) -> Div {
        let label = if waiting { "Esperando o login no navegador…" } else { "Conectar com o Google" };
        let connect = button("drive-connect", label, true, cx).when(!waiting, |b| {
            b.on_click(cx.listener(|_, _, _, cx| {
                ask(ConnectDrive, cx, |this, state, cx| {
                    notify("Google Drive conectado.", cx);
                    this.show(state, cx);
                })
            }))
        });
        line(connect).child(
            button("drive-json", "Trocar o JSON do cliente", false, cx)
                .on_click(cx.listener(|this, _, _, cx| this.choose_client(cx))),
        )
    }

    fn connected(&self, state: &BackupState, cx: &Context<Self>) -> Div {
        let who = format!("Conectado como {}, na pasta “{}”.", state.drive.email, state.drive.folder);
        let this = cx.entity();
        let send = Switch::new("drive-send").checked(state.config.drive).on_click(move |on, _, cx| {
            this.update(cx, |this, cx| this.save(|config| config.drive = *on, cx))
        });
        let run = &state.last;
        let last = match (run.drive_error_at > run.drive_at, run.drive_at) {
            (true, _) => format!("O último envio falhou ({}): {}", when(run.drive_error_at), run.drive_error),
            (false, 0) => "Nenhum envio ainda.".into(),
            (false, at) => format!("Último envio: {} · {}", when(at), run.drive_file),
        };
        let list = button("drive-list", "Ver os backups no Drive", false, cx).on_click(cx.listener(
            |_, _, _, cx| {
                ask(DriveBackups, cx, |this, list, cx| {
                    this.cloud = Some(list);
                    cx.notify();
                })
            },
        ));
        let leave = button("drive-leave", "Desconectar", false, cx)
            .on_click(cx.listener(|_, _, _, cx| ask(DisconnectDrive, cx, Self::show)));
        div()
            .child(row("Enviar cada backup", who, send, cx))
            .child(note(last, cx))
            .child(line(list).child(leave))
            .children(self.cloud_rows(cx))
    }

    fn cloud_rows(&self, cx: &Context<Self>) -> Vec<Div> {
        let Some(list) = &self.cloud else { return Vec::new() };
        if list.is_empty() {
            return vec![line("Nenhum backup no Google Drive ainda.")];
        }
        let restore = |id: String, i: usize| {
            button(("drive-restore", i), "Restaurar", false, cx).on_click(cx.listener(
                move |_, _, window, cx| {
                    let file = request(DownloadBackup(id.clone()), cx);
                    cx.spawn_in(window, async move |this, cx| {
                        let file = file.await;
                        let _ = this.update_in(cx, |this, window, cx| match file {
                            Ok(file) => this.inspect(file, None, window, cx),
                            Err(error) => notify(error.to_string(), cx),
                        });
                    })
                    .detach();
                },
            ))
        };
        let item = |(i, b): (usize, &vesta_contract::backup::DriveBackup)| {
            let text = format!("{} · {} · {}", when(b.created_at), size(b.size), b.computer);
            line(div().flex_1().child(text)).child(restore(b.id.clone(), i))
        };
        list.iter().enumerate().map(item).collect()
    }

    fn choose_client(&mut self, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Usar".into()),
        };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let text = cx.background_spawn(async move { std::fs::read_to_string(path) }).await;
            let _ = this.update(cx, |_, cx| match text {
                Ok(json) => ask(SetDriveClient::Json(json), cx, Self::show),
                Err(_) => notify("Não deu para ler esse arquivo.", cx),
            });
        })
        .detach();
    }
}
