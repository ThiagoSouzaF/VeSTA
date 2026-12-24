//! O que é uma ferramenta, os servidores lógicos e a leitura dos argumentos.

use anyhow::{Context, Result};
use serde_json::{Value, json};
use vesta_contract::{ai::Mode, chat::ChatHead};
use vesta_hub::Hub;

use crate::{app, quest, skills, team};

pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
    /// Anotada como só leitura, para a IA poder usá-la no modo de consulta.
    pub read_only: bool,
}

impl Tool {
    pub fn new(name: &'static str, description: &'static str, schema: Value) -> Self {
        Self { name, description, schema, read_only: false }
    }

    pub fn describe(&self) -> Value {
        let mut out =
            json!({ "name": self.name, "description": self.description, "inputSchema": self.schema });
        if self.read_only {
            out["annotations"] = json!({ "readOnlyHint": true });
        }
        out
    }
}

pub fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
}

pub fn string(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

/// Um argumento de texto obrigatório.
pub fn need<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args[key].as_str().filter(|v| !v.trim().is_empty()).with_context(|| format!("Informe {key}"))
}

/// O dono de um chat, quando ele pertence a outra tela (`questId`, `agentId`...).
pub fn flag<'a>(chat: &'a ChatHead, key: &str) -> Option<&'a Value> {
    chat.extra.get(key).filter(|v| !v.is_null() && **v != false && **v != "")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Quest,
    App,
    Skills,
    Team,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Self::Quest, Self::App, Self::Skills, Self::Team];

    pub fn path(self) -> &'static str {
        match self {
            Self::Quest => "quest",
            Self::App => "app",
            Self::Skills => "skills",
            Self::Team => "team",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Quest => "vesta-quest",
            Self::App => "vesta-app",
            Self::Skills => "vesta-skills",
            Self::Team => "vesta-team",
        }
    }

    pub fn token_env(self) -> &'static str {
        match self {
            Self::Quest => "VESTA_QUEST_TOKEN",
            Self::App => "VESTA_APP_TOKEN",
            Self::Skills => "VESTA_SKILLS_TOKEN",
            Self::Team => "VESTA_TEAM_TOKEN",
        }
    }

    pub async fn allows(self, hub: &Hub, chat: &ChatHead) -> bool {
        match self {
            Self::Quest => quest::allows(hub, chat).await,
            Self::App => app::allows(hub, chat).await,
            Self::Skills => skills::allows(hub, chat).await,
            Self::Team => team::allows(chat),
        }
    }

    pub async fn hint(self, hub: &Hub, chat: &ChatHead) -> Option<String> {
        match self {
            // O resumo da quest, que vai em toda mensagem, já explica as ferramentas dela.
            // O texto de cada turno da equipe já explica as dela.
            Self::Quest | Self::Team => None,
            Self::App => Some(app::hint(chat.mode)),
            Self::Skills => skills::hint(hub, chat).await,
        }
    }

    /// As que este chat vê e pode chamar.
    pub fn tools(self, chat: &ChatHead) -> Vec<Tool> {
        match self {
            Self::Quest => quest::tools(),
            Self::App if chat.mode == Mode::Read => app::read_only(app::tools()),
            Self::App => app::tools(),
            Self::Skills => skills::tools(chat),
            Self::Team => team::tools(),
        }
    }

    pub async fn call(self, hub: &Hub, chat: &ChatHead, name: &str, args: Value) -> Result<Value> {
        match self {
            Self::Quest => quest::call(hub, chat, name, args).await,
            Self::App => app::call(hub, chat, name, args).await,
            Self::Skills => skills::call(hub, chat, name, args).await,
            Self::Team => team::call(hub, chat, name, args).await,
        }
    }
}
