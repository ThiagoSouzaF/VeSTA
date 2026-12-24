use serde::{Deserialize, Serialize};

use crate::{Extra, request};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// Tinta branca no papel preto.
    #[default]
    Ink,
    /// Tinta preta no papel claro.
    Paper,
    /// Temas coloridos de versões antigas abrem como Tinta.
    #[serde(other)]
    Old,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub theme: Theme,
    pub font_scale: f32,
    /// O tamanho do texto das conversas, por cima do tamanho do app.
    pub chat_scale: f32,
    pub memory_enabled: bool,
    pub mascot: bool,
    /// Por quanto tempo uma IA pode ficar viva esperando tarefas em segundo plano.
    pub follow_minutes: u32,
    /// Quantas conversas podem ficar assim ao mesmo tempo.
    pub follow_max: u32,
    #[serde(flatten)]
    pub extra: Extra,
}

/// A escolha de fundo vinda do app antigo; "none" é liso.
const BACKGROUND: &str = "background";

impl Settings {
    /// De 80% a 200%, em passos de 10%.
    pub fn tidy_chat_scale(scale: f32) -> f32 {
        ((scale * 10.).round() / 10.).clamp(0.8, 2.)
    }
    /// Se caracteres caem atrás das telas.
    pub fn rains(&self) -> bool {
        self.extra.get(BACKGROUND).is_none_or(|b| b != "none")
    }
    pub fn set_rain(&mut self, on: bool) {
        self.extra.insert(BACKGROUND.into(), if on { "rain" } else { "none" }.into());
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Ink,
            font_scale: 1.0,
            chat_scale: 1.0,
            memory_enabled: true,
            mascot: true,
            follow_minutes: 120,
            follow_max: 3,
            extra: Extra::new(),
        }
    }
}

pub struct GetSettings;
pub struct SaveSettings(pub Settings);

request! {
    GetSettings => Settings;
    SaveSettings => Settings;
}
