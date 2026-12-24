//! O motor que transcreve a voz: baixar, trocar o idioma e remover.

use gpui_kit::*;
use vesta_contract::{
    Event,
    event::Domain,
    settings::{GetSettings, SaveSettings, Settings},
    voice::{GetVoice, InstallVoice, LANGUAGE, MODELS, RemoveVoice, Voice as Status, VoiceEvent},
};

use super::{line, note, row, section};
use crate::{
    bridge::{ask, listen, tell},
    format::size,
    kit::{button, button_off, confirm, segmented},
};

#[derive(Default)]
pub struct Voice {
    status: Option<Status>,
    settings: Settings,
    /// O que está vindo e quanto já veio, de 0 a 100.
    progress: Option<(&'static str, u64)>,
}

impl Voice {
    pub fn new(cx: &mut Context<Self>) -> Self {
        listen(cx, |this: &mut Self, event, cx| match event {
            Event::Voice(VoiceEvent::Installing { what, done, total }) => {
                this.progress = Some((what, done * 100 / total.max(1)));
                cx.notify();
            }
            Event::Changed(Domain::Voice | Domain::Settings) => this.load(cx),
            _ => {}
        });
        let this = Self::default();
        this.load(cx);
        this
    }

    fn load(&self, cx: &mut Context<Self>) {
        ask(GetVoice, cx, |this, status, cx| {
            this.progress = this.progress.filter(|_| status.installing);
            this.status = Some(status);
            cx.notify();
        });
        ask(GetSettings, cx, |this, settings, cx| {
            this.settings = settings;
            cx.notify();
        });
    }

    fn language(&self, cx: &Context<Self>) -> Div {
        let auto = self.settings.extra.get(LANGUAGE).is_some_and(|l| l == "auto");
        let settings = self.settings.clone();
        let save = move |auto: bool, _: &mut Window, cx: &mut App| {
            let mut settings = settings.clone();
            settings.extra.insert(LANGUAGE.into(), if auto { "auto" } else { "pt" }.into());
            tell(SaveSettings(settings), cx);
        };
        let options = [(false, "Português"), (true, "Detectar")];
        row(
            "Idioma falado",
            "Dizer o idioma deixa a transcrição mais certeira.",
            segmented("language", &options, auto, cx, save),
            cx,
        )
    }
}

impl Render for Voice {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(status) = &self.status else { return div() };
        let (label, body) = section("Voz", cx);
        let model = MODELS.iter().find(|m| Some(m.id) == status.model.as_deref());
        let body = if status.installing {
            let (what, percent) = self.progress.unwrap_or(("Preparando", 0));
            body.child(note("O áudio é transcrito neste computador e nunca é enviado.", cx))
                .child(line(button_off(format!("{what}… {percent}%"), cx)))
        } else if let Some(model) = model {
            let remove = button("remove-voice", "Remover", false, cx).on_click(|_, window, cx| {
                let detail = "O motor e o modelo saem do computador. Dá para baixar de novo depois.";
                confirm("Remover o motor de voz?", detail, "Remover", window, cx, |cx| tell(RemoveVoice, cx));
            });
            let text = format!(
                "Modelo {}, {}. Use o microfone ao lado do campo de mensagem.",
                model.name, model.note
            );
            body.child(row("Motor de voz", text, remove, cx)).child(self.language(cx))
        } else {
            let options = MODELS.iter().enumerate().map(|(i, model)| {
                let label = format!("Baixar o {} ({})", model.name, size(model.bytes));
                button(model.id, label, i == 0, cx)
                    .on_click(|_, _, cx| tell(InstallVoice(model.id.into()), cx))
            });
            let [base, small] = &MODELS;
            let text = format!(
                "Dite as mensagens. A transcrição roda neste computador com o whisper.cpp, sem enviar o áudio a ninguém. \
                 {}: {}. {}: {}.",
                base.name, base.note, small.name, small.note
            );
            body.child(note(text, cx)).child(line(div().flex().flex_wrap().gap_2().children(options)))
        };
        div().child(label).child(body)
    }
}
