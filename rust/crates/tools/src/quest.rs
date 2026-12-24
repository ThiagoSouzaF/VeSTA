//! `vesta-quest`: o chat de uma quest vê, reorganiza e conduz a quest dele. A quest sai do chat dono do token; a IA só
//! informa ids de etapa ou de chat, e os de fora da quest são recusados.

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use vesta_contract::{ai::Provider, chat::*, quests::*};
use vesta_hub::Hub;

use crate::{
    tool::{Tool, flag, need, object, string},
    views,
};

const BY: &str = "chat da quest";

fn lead_of(chat: &ChatHead) -> Option<&str> {
    let lead = flag(chat, "questRole").and_then(Value::as_str) == Some("lead");
    flag(chat, "questId").and_then(Value::as_str).filter(|_| lead)
}

pub async fn allows(hub: &Hub, chat: &ChatHead) -> bool {
    match lead_of(chat) {
        Some(quest) => hub.ask(GetQuest(quest.into())).await.is_ok(),
        None => false,
    }
}

fn step_fields() -> Value {
    let providers = Provider::ALL.map(Provider::id);
    json!({
        "provider": { "type": "string", "enum": providers, "description": "IA da etapa (instalada)." },
        "model": string("Modelo da IA; vazio = padrão da conta. Ao trocar de IA sem informar, volta ao padrão."),
        "mode": { "type": "string", "enum": ["edit", "read", "ask"],
            "description": "edit = acesso completo, read = só consulta, ask = pede permissão." },
        "title": string("Título curto da etapa."),
        "instructions": string("Instruções completas (a IA da etapa não vê a conversa da quest)."),
        "dependsOn": { "type": "array", "items": { "type": "string" },
            "description": "Ids das etapas que precisam terminar antes." },
    })
}

pub fn tools() -> Vec<Tool> {
    let step = || string("Id da etapa (ex.: \"s2\"), como em quest_get.");
    let only_step = || object(json!({ "stepId": step() }), &["stepId"]);
    let nothing = || object(json!({}), &[]);
    let mut update = step_fields();
    update["stepId"] = step();
    let mut add = step_fields();
    add["kind"] = json!({ "type": "string", "enum": ["work", "review"] });
    let read = json!({
        "stepId": step(),
        "chatId": string("Alternativa a stepId: id de um chat de etapa desta quest."),
        "desde": { "type": "integer", "minimum": 0, "description": "Índice da primeira mensagem (padrão 0)." },
        "deslocamento": { "type": "integer", "minimum": 0,
            "description": "Posição em caracteres dentro dessa mensagem (padrão 0)." },
        "limite": { "type": "integer", "minimum": 1, "maximum": 30,
            "description": "Máximo de mensagens por página (padrão 8)." },
    });
    vec![
        Tool::new(
            "quest_get",
            "Estado completo da quest: etapas (IA, modelo, modo, dependências, resultados), IAs disponíveis e diário.",
            nothing(),
        ),
        Tool::new(
            "step_update",
            "Altera IA, modelo, modo, título, instruções ou dependências de uma etapa pendente ou com problema (a quest pode estar rodando). Etapas rodando, concluídas ou puladas são recusadas.",
            object(update, &["stepId"]),
        ),
        Tool::new(
            "step_add",
            "Acrescenta uma etapa pendente ao fim do plano.",
            object(add, &["title", "instructions"]),
        ),
        Tool::new(
            "step_remove",
            "Remove uma etapa pendente (as que dependiam dela herdam suas dependências).",
            only_step(),
        ),
        Tool::new("step_retry", "Tenta de novo uma etapa com problema.", only_step()),
        Tool::new("step_skip", "Pula uma etapa pendente ou com problema.", only_step()),
        Tool::new("quest_start", "Inicia a quest (rascunho com plano válido).", nothing()),
        Tool::new(
            "quest_pause",
            "Pausa a quest: as etapas em curso terminam e nenhuma nova começa.",
            nothing(),
        ),
        Tool::new("quest_resume", "Retoma uma quest pausada.", nothing()),
        Tool::new(
            "chat_read",
            "Lê o histórico COMPLETO do chat de uma etapa, em páginas, com atividades, subagentes e comandos resumidos. Se \"proximo\" vier preenchido, chame de novo com desde/deslocamento dele.",
            object(read, &[]),
        ),
        Tool::new(
            "chat_send",
            "Envia uma mensagem ao chat de uma etapa. Falha se o chat estiver respondendo.",
            object(
                json!({ "stepId": step(),
                    "mensagem": string("Texto enviado como se a pessoa o tivesse digitado nesse chat.") }),
                &["stepId", "mensagem"],
            ),
        ),
        Tool::new(
            "activity_get",
            "Tarefas em andamento nos chats desta quest: respostas, comandos, subagentes e segundo plano.",
            nothing(),
        ),
        Tool::new(
            "task_stop",
            "Encerra uma tarefa em andamento (taskId vem de activity_get) num chat desta quest.",
            object(
                json!({ "chatId": string("Id do chat da etapa."), "taskId": string("Id da tarefa.") }),
                &["chatId", "taskId"],
            ),
        ),
        Tool::new("chat_stop", "Interrompe a resposta em andamento do chat de uma etapa.", only_step()),
    ]
}

/// A etapa (pelo id dela ou do chat) DESTA quest, e o chat dela.
async fn step_chat<'a>(hub: &Hub, q: &'a Quest, args: &Value) -> Result<(&'a Step, ChatHead)> {
    let step = if let Ok(id) = need(args, "stepId") {
        q.step(id).with_context(|| format!("Etapa não encontrada nesta quest: {id}"))?
    } else {
        let chat = need(args, "chatId").context("Informe stepId ou chatId")?;
        let found = q.steps.iter().find(|s| s.chat_id.as_deref() == Some(chat));
        found.context("Esse chat não pertence a nenhuma etapa desta quest")?
    };
    let Some(chat) = &step.chat_id else {
        bail!("A etapa \"{}\" ainda não começou: não há chat", step.title)
    };
    let gone = || format!("O chat da etapa \"{}\" não existe mais", step.title);
    let head = hub.ask(GetChat(chat.clone())).await.with_context(gone)?;
    Ok((step, head))
}

async fn log(hub: &Hub, quest: &str, text: String) -> Result<()> {
    hub.ask(LogQuest { id: quest.into(), text }).await
}

fn step_result(q: &Quest, step: &str) -> Value {
    let view = q.step(step).map(|s| {
        json!({ "id": s.id, "titulo": s.title, "status": s.status, "ia": s.provider, "modelo": s.model,
            "modo": s.mode, "dependeDe": s.depends_on })
    });
    json!({ "ok": true, "situacao": q.status, "etapa": view })
}

fn spec(args: &Value) -> Result<StepSpec> {
    serde_json::from_value(args.clone()).context("Argumentos da etapa inválidos")
}

pub async fn call(hub: &Hub, chat: &ChatHead, name: &str, args: Value) -> Result<Value> {
    let id = lead_of(chat).context("Este chat não conduz uma quest")?.to_owned();
    match name {
        "quest_get" => views::quest_state(hub, &id).await,
        "step_update" => {
            let step = need(&args, "stepId")?.to_owned();
            let change = StepSpec { id: None, ..spec(&args)? };
            let request = UpdateStep { id, step: step.clone(), change, by: BY.into() };
            Ok(step_result(&hub.ask(request).await?, &step))
        }
        "step_add" => {
            let q = hub.ask(AddStep { id, spec: spec(&args)?, by: BY.into() }).await?;
            let added = q.steps.last().context("A etapa não foi criada")?.id.clone();
            Ok(step_result(&q, &added))
        }
        "step_remove" => {
            let step = need(&args, "stepId")?.to_owned();
            let q = hub.ask(RemoveStep { id, step: step.clone(), by: BY.into() }).await?;
            let left: Vec<&str> = q.steps.iter().map(|s| s.id.as_str()).collect();
            Ok(json!({ "ok": true, "situacao": q.status, "removida": step, "restantes": left }))
        }
        "step_retry" | "step_skip" => {
            let step = need(&args, "stepId")?.to_owned();
            let (q, what) = if name == "step_retry" {
                (hub.ask(RetryStep { id: id.clone(), step: step.clone() }).await?, "nova tentativa de")
            } else {
                (hub.ask(SkipStep { id: id.clone(), step: step.clone() }).await?, "pulou")
            };
            log(hub, &id, format!("Chat da quest: {what} {step}.")).await?;
            Ok(step_result(&q, &step))
        }
        "quest_start" | "quest_pause" | "quest_resume" => {
            let (q, what) = match name {
                "quest_start" => (hub.ask(StartQuest(id.clone())).await?, "iniciou"),
                "quest_pause" => (hub.ask(PauseQuest(id.clone())).await?, "pausou"),
                _ => (hub.ask(ResumeQuest(id.clone())).await?, "retomou"),
            };
            log(hub, &id, format!("Chat da quest: {what} a quest.")).await?;
            Ok(json!({ "ok": true, "situacao": q.status, "tool": name }))
        }
        "activity_get" => views::activity(hub, &hub.ask(GetQuest(id)).await?).await,
        _ => on_step_chat(hub, &id, name, args).await,
    }
}

async fn on_step_chat(hub: &Hub, id: &str, name: &str, args: Value) -> Result<Value> {
    let q = hub.ask(GetQuest(id.into())).await?;
    let (step, chat) = step_chat(hub, &q, &args).await?;
    let title = &step.title;
    let answering = hub.ask(Running).await?.contains(&chat.id);
    match name {
        "chat_read" => {
            let mut page = views::read_chat(hub, &chat, &args, answering).await?;
            page["etapa"] = json!(step.id);
            Ok(page)
        }
        "chat_send" => {
            if answering {
                bail!("O chat da etapa \"{title}\" está respondendo agora; espere terminar ou use chat_stop");
            }
            let text = need(&args, "mensagem")?.to_owned();
            hub.ask(SendMessage { chat: chat.id.clone(), text, ..Default::default() }).await?;
            log(hub, id, format!("Mensagem enviada ao chat da etapa \"{title}\" (chat da quest).")).await?;
            Ok(json!({ "etapa": step.id, "chatId": chat.id, "enviada": true }))
        }
        "chat_stop" => {
            if !answering {
                bail!("O chat da etapa \"{title}\" não está respondendo");
            }
            hub.ask(StopChat(chat.id.clone())).await?;
            log(hub, id, format!("Resposta da etapa \"{title}\" interrompida (chat da quest).")).await?;
            Ok(json!({ "etapa": step.id, "interrompida": true }))
        }
        "task_stop" => {
            let task = need(&args, "taskId")?.to_owned();
            hub.ask(StopTask { chat: chat.id.clone(), task: task.clone() }).await?;
            log(hub, id, format!("Tarefa encerrada no chat da etapa \"{title}\" (chat da quest).")).await?;
            Ok(json!({ "etapa": step.id, "tarefa": task, "encerrada": true }))
        }
        _ => bail!("Ferramenta indisponível: {name}"),
    }
}
