//! Quests pedidas numa conversa: "monte uma quest para lançar o site e já inicie" vira uma quest do projeto do chat,
//! planejada por uma IA (ou com as etapas que o chat já escreveu).

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use vesta_contract::{
    ai::{Connections, Provider},
    chat::ChatHead,
    project::Projects,
    quests::*,
    tools::{OpenScreen, Screen},
};
use vesta_hub::Hub;

use crate::{
    tool::{Tool, need, object, string},
    views,
};

pub fn tools() -> Vec<Tool> {
    let providers = Provider::ALL.map(Provider::id);
    let choice = |description: &str, values: &[&str]| json!({ "type": "string", "description": description, "enum": values });
    let step = object(
        json!({
            "id": string("Id curto da etapa (\"s1\", \"s2\"...), para dependsOn."),
            "title": string("Título curto."),
            "instructions": string("Instruções completas: a IA da etapa não vê esta conversa."),
            "provider": choice("IA da etapa.", &providers),
            "model": string("Modelo; vazio = padrão da conta."),
            "mode": choice("edit = acesso completo, read = só consulta, ask = pede permissão.",
                &["edit", "read", "ask"]),
            "dependsOn": { "type": "array", "items": { "type": "string" },
                "description": "Ids das etapas que precisam terminar antes." },
        }),
        &["title", "instructions"],
    );
    let create = json!({
        "title": string("Título curto da quest."),
        "goal": string("Objetivo completo, com o que conta como pronto."),
        "guidelines": string("Regras e preferências para todas as etapas (opcional)."),
        "steps": { "type": "array", "items": step, "description": "Plano pronto (opcional, até 12 etapas)." },
        "planner": choice("IA que planeja quando não há steps (padrão: a desta conversa).", &providers),
        "start": { "type": "boolean", "description": "Iniciar sem esperar a pessoa revisar o plano." },
    });
    let by_id = || {
        object(json!({ "id": string("Id da quest (de vesta_quest_list ou vesta_quest_create).") }), &["id"])
    };
    vec![
        Tool::new(
            "vesta_quest_create",
            "Cria uma quest no VeSTA, no projeto desta conversa. Sem \"steps\", uma IA planeja as etapas (planner); com \"steps\", usa as suas. Com start=true ela começa sozinha (logo, ou assim que o plano ficar pronto). Use só quando a pessoa pedir uma quest; confirme objetivo e se deve iniciar.",
            object(create, &["title", "goal"]),
        ),
        Tool::new(
            "vesta_quest_list",
            "Quests do VeSTA, com situação e progresso (as deste projeto primeiro).",
            object(json!({}), &[]),
        ),
        Tool::new(
            "vesta_quest_get",
            "Situação completa de uma quest: etapas, IAs, resultados e diário.",
            by_id(),
        ),
        Tool::new(
            "vesta_quest_start",
            "Inicia uma quest em rascunho (com plano pronto) ou retoma uma pausada.",
            by_id(),
        ),
        Tool::new(
            "vesta_quest_pause",
            "Pausa uma quest: as etapas em curso terminam e nenhuma nova começa.",
            by_id(),
        ),
        Tool::new(
            "vesta_quest_open",
            "Abre a quest na tela de Quests do VeSTA para a pessoa acompanhar.",
            by_id(),
        ),
    ]
}

async fn summary(hub: &Hub, q: &Quest) -> Result<Value> {
    let p = q.progress();
    let projects = hub.ask(Projects).await?;
    let project = projects.iter().find(|x| Some(&x.id) == q.project_id.as_ref());
    let status = if q.planning_running() { json!("planejando") } else { json!(q.status) };
    Ok(json!({
        "id": q.id, "titulo": q.title, "situacao": status, "etapas": format!("{}/{}", p.done, p.total),
        "projeto": project.map_or("Espaço pessoal", |x| &x.name), "iniciaSozinha": q.auto_start,
    }))
}

/// A IA pedida, a da conversa ou a primeira instalada.
async fn planner(hub: &Hub, chat: &ChatHead, asked: &Value) -> Result<Provider> {
    let mut connections = hub.ask(Connections::default()).await?;
    connections.retain(|c| c.exe.is_some());
    connections.sort_by_key(|c| c.provider);
    let installed = |p: Provider| connections.iter().any(|c| c.provider == p);
    let asked = Provider::ALL.into_iter().find(|p| asked == p.id());
    let wanted = [asked, Some(chat.provider)].into_iter().flatten().find(|p| installed(*p));
    wanted.or_else(|| connections.first().map(|c| c.provider)).context("Nenhuma IA instalada para planejar")
}

async fn create(hub: &Hub, chat: &ChatHead, args: Value) -> Result<Value> {
    let start = args["start"] == true;
    let steps: Vec<StepSpec> = match &args["steps"] {
        Value::Null => Vec::new(),
        steps => serde_json::from_value(steps.clone()).context("Etapas inválidas")?,
    };
    let planned_by = match steps.is_empty() {
        true => Some(planner(hub, chat, &args["planner"]).await?),
        false => None,
    };
    let text = |key: &str| args[key].as_str().unwrap_or_default().to_owned();
    let new = NewQuest {
        title: text("title"),
        goal: text("goal"),
        guidelines: text("guidelines"),
        project_id: chat.project_id.clone(),
        steps,
        planner: planned_by.map(|p| (p, String::new())),
        auto_start: start,
        ..Default::default()
    };
    let mut q = hub.ask(CreateQuest(new)).await?;
    if planned_by.is_none() && start {
        q = hub.ask(StartQuest(q.id)).await?;
    }
    let asked = if start { " e pediu para iniciar." } else { "." };
    super::notice(hub, chat, format!("criou a quest \"{}\"{asked}", q.title)).await;
    let next = match planned_by {
        None if start => "Rodando. Acompanhe com vesta_quest_get.".into(),
        None => "Rascunho com plano: a pessoa pode revisar, ou use vesta_quest_start.".into(),
        Some(p) => {
            let after = if start {
                "; inicia sozinha quando o plano ficar pronto."
            } else {
                "; depois revise e inicie."
            };
            format!("Planejando com {}{after}", p.id())
        }
    };
    Ok(json!({ "ok": true, "quest": summary(hub, &q).await?, "proximo": next }))
}

pub async fn call(hub: &Hub, chat: &ChatHead, name: &str, args: Value) -> Result<Value> {
    match name {
        "vesta_quest_create" => create(hub, chat, args).await,
        "vesta_quest_list" => {
            let mut quests = hub.ask(Quests).await?;
            quests.sort_by_key(|q| q.project_id != chat.project_id);
            let mut list = Vec::new();
            for q in &quests {
                list.push(summary(hub, q).await?);
            }
            Ok(json!({ "quests": list }))
        }
        "vesta_quest_get" => views::quest_state(hub, need(&args, "id")?).await,
        "vesta_quest_start" => {
            let id = need(&args, "id")?.to_owned();
            let q = match hub.ask(GetQuest(id.clone())).await?.status {
                QuestStatus::Paused => hub.ask(ResumeQuest(id)).await?,
                _ => hub.ask(StartQuest(id)).await?,
            };
            super::notice(hub, chat, format!("iniciou a quest \"{}\".", q.title)).await;
            Ok(json!({ "ok": true, "quest": summary(hub, &q).await? }))
        }
        "vesta_quest_pause" => {
            let q = hub.ask(PauseQuest(need(&args, "id")?.into())).await?;
            super::notice(hub, chat, format!("pausou a quest \"{}\".", q.title)).await;
            Ok(json!({ "ok": true, "quest": summary(hub, &q).await? }))
        }
        "vesta_quest_open" => {
            let q = hub.ask(GetQuest(need(&args, "id")?.into())).await?;
            hub.ask(OpenScreen(Screen::Quest(q.id.clone()))).await?;
            Ok(json!({ "ok": true, "aberta": q.id }))
        }
        _ => bail!("Ferramenta indisponível: {name}"),
    }
}
