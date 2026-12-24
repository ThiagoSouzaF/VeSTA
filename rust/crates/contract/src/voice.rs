//! Ditar com a voz. A gravação e a transcrição acontecem neste computador.

use crate::request;

/// O limite de uma gravação.
pub const MAX_SECONDS: u32 = 120;

/// A preferência do idioma falado, em [`Settings::extra`](crate::settings::Settings): `auto` detecta; sem ela, português.
pub const LANGUAGE: &str = "voiceLang";

pub struct VoiceModel {
    pub id: &'static str,
    pub name: &'static str,
    pub note: &'static str,
    pub bytes: u64,
}

pub const MODELS: [VoiceModel; 2] = [
    VoiceModel { id: "base", name: "Base", note: "rápido, bom para frases curtas", bytes: 147_951_465 },
    VoiceModel { id: "small", name: "Small", note: "melhor em português", bytes: 487_601_967 },
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Voice {
    /// O modelo instalado. `None`: falta baixar o motor.
    pub model: Option<String>,
    pub installing: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum VoiceEvent {
    /// O download andou: o que está vindo e quantos bytes de quantos.
    Installing { what: &'static str, done: u64, total: u64 },
    /// Gravando: há quantos segundos e o volume, de 0 a 1.
    Recording { seconds: u32, level: f32 },
}

pub struct GetVoice;
/// Baixa o motor e o modelo, pelo `id`. Só responde quando terminar.
pub struct InstallVoice(pub String);
pub struct RemoveVoice;
/// Abre o microfone. Responde quando ele já está gravando.
pub struct StartRecording;
/// Para de gravar e devolve o que foi dito; vazio se não ouviu fala.
pub struct Transcribe;
pub struct CancelRecording;

request! {
    GetVoice => Voice;
    InstallVoice => ();
    RemoveVoice => ();
    StartRecording => ();
    Transcribe => String;
    CancelRecording => ();
}
