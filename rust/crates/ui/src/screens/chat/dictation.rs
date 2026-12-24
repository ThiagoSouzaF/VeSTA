//! O microfone de quem escreve: um clique grava, outro transcreve neste computador. O texto entra no campo; nada é
//! enviado sozinho.

use gpui_kit::{assets::IconName, *};
use vesta_contract::{
    Event,
    voice::{CancelRecording, GetVoice, MAX_SECONDS, StartRecording, Transcribe, VoiceEvent},
};

use crate::{
    bridge::{ask, events, notify, request, tell},
    kit::{confirm, hud, icon_button},
    nav::{self, Route},
    theme::ActiveInk,
};

const BARS: [f32; 5] = [0.35, 0.7, 1.0, 0.7, 0.35];

/// O que a pessoa disse, pronto para entrar no campo.
pub struct Said(pub String);
impl EventEmitter<Said> for Dictation {}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Idle,
    Recording,
    Transcribing,
}

pub struct Dictation {
    phase: Phase,
    seconds: u32,
    level: f32,
}

impl Dictation {
    pub fn new(window: &Window, cx: &mut Context<Self>) -> Self {
        let mut events = events(cx);
        cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.recv().await {
                let Event::Voice(VoiceEvent::Recording { seconds, level }) = event else { continue };
                if this.update(cx, |this, cx| this.heard(seconds, level, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        // Sair da tela no meio de uma gravação fecha o microfone.
        cx.on_release(|this, cx| {
            if this.phase == Phase::Recording {
                tell(CancelRecording, cx);
            }
        })
        .detach();
        Self { phase: Phase::Idle, seconds: 0, level: 0. }
    }

    pub fn recording(&self) -> bool {
        self.phase == Phase::Recording
    }

    fn heard(&mut self, seconds: u32, level: f32, cx: &mut Context<Self>) {
        if self.phase != Phase::Recording {
            return;
        }
        (self.seconds, self.level) = (seconds, level);
        cx.notify();
        if seconds >= MAX_SECONDS {
            self.finish(cx);
        }
    }

    fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let voice = request(GetVoice, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(voice) = voice.await else { return };
            let _ =
                this.update_in(
                    cx,
                    |this, window, cx| {
                        if voice.model.is_some() { this.record(cx) } else { invite(window, cx) }
                    },
                );
        })
        .detach();
    }

    fn record(&mut self, cx: &mut Context<Self>) {
        ask(StartRecording, cx, |this, (), cx| {
            (this.phase, this.seconds, this.level) = (Phase::Recording, 0, 0.);
            cx.notify();
        });
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        self.phase = Phase::Transcribing;
        cx.notify();
        let text = request(Transcribe, cx);
        cx.spawn(async move |this, cx| {
            let text = text.await;
            let _ = this.update(cx, |this, cx| {
                this.phase = Phase::Idle;
                cx.notify();
                match text {
                    Ok(text) if text.is_empty() => {
                        notify("Não ouvi nenhuma fala. Tente mais perto do microfone.", cx)
                    }
                    Ok(text) => cx.emit(Said(text)),
                    Err(error) => notify(error.to_string(), cx),
                }
            });
        })
        .detach();
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.phase = Phase::Idle;
        tell(CancelRecording, cx);
        cx.notify();
    }
}

/// Sem o motor, o primeiro clique explica o que falta e leva até lá.
fn invite(window: &mut Window, cx: &mut App) {
    let detail =
        "A transcrição roda no seu computador, sem enviar o áudio a ninguém. Falta baixar o motor de voz.";
    confirm("Ditar com a sua voz", detail, "Escolher o motor", window, cx, |cx| nav::go(Route::Settings, cx));
}

/// O texto a inserir na posição `at`, com espaço onde as palavras ficariam coladas.
pub fn spaced(text: &str, at: usize, said: &str) -> String {
    let (before, after) = text.split_at(at);
    let lead = before.chars().next_back().is_some_and(|c| !c.is_whitespace());
    let trail = after.chars().next().is_some_and(|c| !c.is_whitespace() && !".,;:!?)".contains(c));
    format!("{}{}{}", if lead { " " } else { "" }, said.trim(), if trail { " " } else { "" })
}

impl Render for Dictation {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let (icon, label) = match self.phase {
            Phase::Recording => (IconName::Square, "Parar e transcrever"),
            _ => (IconName::Mic, "Ditar (a transcrição roda no seu computador)"),
        };
        let button = icon_button("dictate", icon, label, cx).on_click(cx.listener(|this, _, window, cx| {
            match this.phase {
                Phase::Idle => this.begin(window, cx),
                Phase::Recording => this.finish(cx),
                Phase::Transcribing => {}
            }
        }));
        let live = match self.phase {
            Phase::Idle => return div().child(button),
            Phase::Transcribing => hud("Transcrevendo…"),
            Phase::Recording => {
                let bars = BARS.map(|part| {
                    let height = (self.level * part * 1.6).clamp(0.12, 1.) * 14.;
                    div().w(px(2.)).h(px(height)).bg(ink.ink)
                });
                let time = |s: u32| format!("{}:{:02}", s / 60, s % 60);
                hud(format!("{} / {} · Esc cancela", time(self.seconds), time(MAX_SECONDS)))
                    .flex()
                    .flex_row_reverse()
                    .items_center()
                    .gap_2()
                    .child(div().flex().items_center().gap(px(2.)).h(px(14.)).children(bars))
            }
        };
        div().flex().items_center().gap_1().child(button).child(live.text_color(ink.muted))
    }
}

#[cfg(test)]
mod tests {
    use super::spaced;

    #[test]
    fn dictated_words_never_stick_to_the_ones_around() {
        assert_eq!(spaced("", 0, " olá "), "olá");
        assert_eq!(spaced("diga", 4, "olá"), " olá");
        assert_eq!(spaced("diga mundo", 5, "olá"), "olá ");
        assert_eq!(spaced("diga.", 4, "olá"), " olá");
    }
}
