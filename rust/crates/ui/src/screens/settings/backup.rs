//! O backup deste computador: onde fica, quando é feito e a senha.

use gpui_kit::{
    component::input::{Input, InputState},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    Event,
    backup::{
        Auto, BackupConfig, BackupNow, BackupState, DriveBackup, GetBackupState, SaveBackupConfig,
        SetBackupPassword,
    },
    event::Domain,
};

use super::{line, note, restore::Locked, row, section};
use crate::{
    bridge::{ask, listen, notify},
    format::{size, when},
    kit::{button, segmented},
};

const AUTO: [(Auto, &str); 3] =
    [(Auto::Off, "Desligado"), (Auto::Daily, "Todo dia"), (Auto::Weekly, "Toda semana")];
const KEEP: [(usize, &str); 5] = [(3, "3"), (5, "5"), (10, "10"), (20, "20"), (30, "30")];
const MIN_PASSWORD: usize = 8;

pub struct Backup {
    pub(super) state: Option<BackupState>,
    /// Os backups do Google Drive, depois que a pessoa pede para ver.
    pub(super) cloud: Option<Vec<DriveBackup>>,
    pub(super) locked: Option<Locked>,
    pub(super) password: Entity<InputState>,
    new_password: [Entity<InputState>; 2],
    editing_password: bool,
}

impl Backup {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        listen(cx, |this, event, cx| {
            if matches!(event, Event::Changed(Domain::Backup)) {
                this.load(cx);
            }
        });
        let mut secret = |hint: &'static str, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(hint))
        };
        let mut this = Self {
            state: None,
            cloud: None,
            locked: None,
            password: secret("Senha do backup", cx),
            new_password: [secret("Senha (mínimo 8 caracteres)", cx), secret("Repita a senha", cx)],
            editing_password: false,
        };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        ask(GetBackupState, cx, Self::show);
    }

    pub(super) fn show(&mut self, state: BackupState, cx: &mut Context<Self>) {
        self.state = Some(state);
        cx.notify();
    }

    pub(super) fn save(&mut self, change: impl FnOnce(&mut BackupConfig), cx: &mut Context<Self>) {
        let Some(state) = &self.state else { return };
        let mut config = state.config.clone();
        change(&mut config);
        ask(SaveBackupConfig(config), cx, Self::show);
    }

    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Usar esta pasta".into()),
        };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await
                && let Some(folder) = paths.first()
            {
                let folder = folder.to_string_lossy().into_owned();
                let _ = this.update(cx, |this, cx| this.save(|config| config.folder = folder, cx));
            }
        })
        .detach();
    }

    fn save_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [first, second] = self.new_password.each_ref().map(|input| input.read(cx).value());
        if first.chars().count() < MIN_PASSWORD {
            return notify(format!("Use pelo menos {MIN_PASSWORD} caracteres."), cx);
        }
        if first != second {
            return notify("As senhas não batem.", cx);
        }
        self.close_password(window, cx);
        ask(SetBackupPassword(first.to_string()), cx, |this, state, cx| {
            notify("Os próximos backups saem protegidos por senha.", cx);
            this.show(state, cx);
        });
    }

    fn close_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_password = false;
        for input in &self.new_password {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        cx.notify();
    }

    fn password_row(&self, state: &BackupState, cx: &Context<Self>) -> Div {
        let (text, control) = if state.protected {
            let remove = button("password-off", "Tirar a senha", false, cx)
                .on_click(cx.listener(|_, _, _, cx| ask(SetBackupPassword(String::new()), cx, Self::show)));
            ("Ligado. Guarde a senha: sem ela não dá para restaurar em outro computador.", remove)
        } else {
            let set =
                button("password-on", "Definir senha", false, cx).on_click(cx.listener(|this, _, _, cx| {
                    this.editing_password = true;
                    cx.notify();
                }));
            ("Criptografa o backup inteiro antes de ir para a pasta ou para o Google Drive.", set)
        };
        let fields = self.editing_password.then(|| {
            let [first, second] =
                self.new_password.each_ref().map(|i| div().w(px(230.)).child(Input::new(i)));
            line(first)
                .child(second)
                .child(
                    button("password-save", "Salvar senha", true, cx)
                        .on_click(cx.listener(|this, _, window, cx| this.save_password(window, cx))),
                )
                .child(
                    button("password-cancel", "Cancelar", false, cx)
                        .on_click(cx.listener(|this, _, window, cx| this.close_password(window, cx))),
                )
        });
        div().child(row("Proteger com senha", text, control, cx)).children(fields)
    }

    fn actions(&self, state: &BackupState, cx: &Context<Self>) -> impl IntoElement {
        let folder = state.folder.clone();
        let label = if state.running { "Fazendo backup…" } else { "Fazer backup agora" };
        let busy = state.running;
        line(button("backup-now", label, true, cx).when(!busy, |b| {
            b.on_click(cx.listener(|_, _, _, cx| {
                ask(BackupNow, cx, |this, state, cx| {
                    notify("Backup salvo.", cx);
                    this.show(state, cx);
                })
            }))
        }))
        .child(
            button("backup-folder", "Abrir a pasta", false, cx)
                .on_click(move |_, _, cx| cx.open_with_system(&folder)),
        )
        .child(
            button("backup-restore", "Restaurar de um arquivo", false, cx)
                .on_click(cx.listener(|this, _, window, cx| this.choose_backup(window, cx))),
        )
    }
}

/// "Último backup: hoje, 12 MB", e o que deu errado depois dele.
fn last(state: &BackupState) -> String {
    let run = &state.last;
    let mut text = match run.last_at {
        0 => "Nenhum backup feito ainda.".to_owned(),
        at => format!("Último backup: {} · {}", when(at), size(run.last_size)),
    };
    if !run.last_warning.is_empty() {
        text += &format!(" · {}", run.last_warning);
    }
    if run.last_error_at > run.last_at {
        text += &format!("\nA última tentativa falhou ({}): {}", when(run.last_error_at), run.last_error);
    }
    if let Some(restore) = &run.last_restore {
        text += &format!("\nRestaurado em {}.", when(restore.at));
        if !restore.errors.is_empty() {
            text += &format!(" Não voltou: {}", restore.errors.join("; "));
        }
    }
    text
}

impl Render for Backup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(state) = self.state.clone() else { return div() };
        let this = cx.entity();
        let (auto, keep) = (this.clone(), this);
        let choose = button("choose-folder", "Escolher pasta", false, cx)
            .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx)));
        let auto = segmented("auto", &AUTO, state.config.auto, cx, move |value, _, cx| {
            auto.update(cx, |this, cx| this.save(|config| config.auto = value, cx))
        });
        let keep = segmented("keep", &KEEP, state.config.keep, cx, move |value, _, cx| {
            keep.update(cx, |this, cx| this.save(|config| config.keep = value, cx))
        });
        let (title, panel) = section("Backup", cx);
        let panel = panel
            .child(row("Pasta dos backups", state.folder.to_string_lossy().into_owned(), choose, cx))
            .child(row("Backup automático", "Em segundo plano, com o VeSTA aberto.", auto, cx))
            .child(row("Quantos guardar", "Os mais antigos são apagados.", keep, cx))
            .child(self.password_row(&state, cx))
            .child(note(last(&state), cx))
            .child(self.actions(&state, cx))
            .children(self.password_line(cx));
        div().child(title).child(panel).child(self.drive(&state, cx))
    }
}
