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
    pub memory_enabled: bool,
    pub mascot: bool,
    /// Por quanto tempo uma IA pode ficar viva esperando tarefas em segundo plano.
    pub follow_minutes: u32,
    /// Quantas conversas podem ficar assim ao mesmo tempo.
    pub follow_max: u32,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Ink,
            font_scale: 1.0,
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
