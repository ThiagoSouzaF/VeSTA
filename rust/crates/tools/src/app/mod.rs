//! `vesta-app`: uma conversa vê e muda as preferências do VeSTA, faz backups e cuida de quests, quando a pessoa pede.
//! Restaurar, o controle pelo celular e o login no Google nunca são feitos por um chat.

mod quests;
mod settings;

use anyhow::Result;
use serde_json::Value;
use vesta_contract::{
    ai::Mode,
    chat::ChatHead,
    settings::GetSettings,
    tools::{Notify, OpenScreen, Screen},
};
use vesta_hub::Hub;

use crate::tool::{Tool, flag, need};

const READ_ONLY: [&str; 6] = [
    "vesta_settings_get",
    "vesta_backup_list",
    "vesta_open_settings",
    "vesta_quest_list",
    "vesta_quest_get",
    "vesta_quest_open",
];

/// Todo chat com que a pessoa conversa. As etapas de quest são conduzidas pela quest, e quem trabalha sozinho (agent,
/// equipe, tarefas internas) nunca muda as preferências.
pub async fn allows(hub: &Hub, chat: &ChatHead) -> bool {
    let lead = chat.extra.get("questRole").is_some_and(|role| role == "lead");
    let internal = ["skillDraft", "memoryConsolidation", "refineRun", "agentId", "teamId"];
    if (flag(chat, "questId").is_some() && !lead) || internal.iter().any(|k| flag(chat, k).is_some()) {
        return false;
    }
    let off = |s: vesta_contract::settings::Settings| s.extra.get("chatSettings") == Some(&false.into());
    hub.ask(GetSettings).await.is_ok_and(|s| !off(s))
}

pub fn hint(mode: Mode) -> String {
    let can = if mode == Mode::Read {
        "você pode consultar as preferências e as quests do VeSTA e abrir as telas dele; neste modo, não altere nada."
    } else {
        "você pode consultar e mudar as preferências do VeSTA (aparência, memória, segundo plano e backup), fazer backups e criar, iniciar e acompanhar quests (vesta_quest_*), quando a pessoa pedir. Não faça nada disso por conta própria."
    };
    format!("Pelas ferramentas do servidor \"vesta-app\" {can}")
}

pub fn tools() -> Vec<Tool> {
    let mut tools = settings::tools();
    tools.extend(quests::tools());
    tools
}

/// Chats em "Só consulta" veem e abrem telas, mas não mudam nada.
pub fn read_only(mut tools: Vec<Tool>) -> Vec<Tool> {
    tools.retain(|t| READ_ONLY.contains(&t.name));
    tools
}

/// Conta à pessoa o que a conversa fez. Sem tela para mostrar, a ferramenta segue.
async fn notice(hub: &Hub, chat: &ChatHead, what: String) {
    let _ = hub.ask(Notify(format!("“{}” {what}", chat.title))).await;
}

pub async fn call(hub: &Hub, chat: &ChatHead, name: &str, args: Value) -> Result<Value> {
    match name {
        "vesta_open_settings" => {
            let section = need(&args, "section")?;
            anyhow::ensure!(settings::SECTIONS.contains(&section), "Seção desconhecida: {section}");
            hub.ask(OpenScreen(Screen::Settings(section.into()))).await?;
            Ok(serde_json::json!({ "ok": true, "aberto": format!("Preferências → {section}") }))
        }
        name if name.starts_with("vesta_quest_") => quests::call(hub, chat, name, args).await,
        _ => settings::call(hub, chat, name, args).await,
    }
}
