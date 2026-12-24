//! As únicas operações que um celular pareado pode pedir. Qualquer outra responde 403, exista ou não. Cada uma
//! confere e limita os argumentos; campos desconhecidos são ignorados.

use serde_json::{Map, Value};
use vesta_contract::{
    ai::{Mode, Provider},
    chat::Decision,
};

use crate::refusal::Refusal;

mod quests;
pub use quests::QuestCall;

const MAX_TEXT: usize = 50_000;
const MAX_MODEL: usize = 120;
const MAX_ATTACHMENTS: usize = 10;

#[derive(Debug)]
pub enum Call {
    Bootstrap,
    Send { chat: String, text: String, attachments: Vec<String> },
    AttachmentData { chat: String, id: String, full: bool },
    Stop { chat: String },
    StopTask { chat: String, task: String },
    Quest(QuestCall),
    Answer { id: String, decision: Decision },
    CreateChat { provider: Provider, model: String, mode: Option<Mode>, project: Option<String> },
    UpdateChat { chat: String, model: Option<String>, mode: Option<Mode> },
    Usage,
}

fn invalid(field: &str) -> Refusal {
    Refusal::new(400, format!("Campo inválido: {field}"))
}

struct Args<'a>(Option<&'a Map<String, Value>>);

impl Args<'_> {
    fn get(&self, field: &str) -> Option<&Value> {
        self.0.and_then(|m| m.get(field))
    }

    fn need(&self, field: &str) -> Result<&Value, Refusal> {
        self.get(field).ok_or_else(|| Refusal::new(400, format!("Campo obrigatório: {field}")))
    }

    fn text(&self, field: &str, max: usize) -> Result<Option<String>, Refusal> {
        let Some(value) = self.get(field) else { return Ok(None) };
        let text = value.as_str().ok_or_else(|| invalid(field))?;
        if text.chars().count() > max {
            return Err(Refusal::new(400, format!("Campo grande demais: {field}")));
        }
        Ok(Some(text.into()))
    }

    fn flag(&self, field: &str) -> Result<Option<bool>, Refusal> {
        self.get(field).map(|v| v.as_bool().ok_or_else(|| invalid(field))).transpose()
    }

    fn id(&self, field: &str) -> Result<String, Refusal> {
        valid_id(self.need(field)?).ok_or_else(|| invalid(field))
    }

    fn provider(&self, field: &str) -> Result<Option<Provider>, Refusal> {
        let Some(value) = self.get(field) else { return Ok(None) };
        serde_json::from_value(value.clone()).map(Some).map_err(|_| invalid(field))
    }

    fn project(&self) -> Result<Option<String>, Refusal> {
        match self.get("projectId") {
            None | Some(Value::Null) => Ok(None),
            Some(v) => valid_id(v).map(Some).ok_or_else(|| invalid("projectId")),
        }
    }

    fn mode(&self) -> Result<Option<Mode>, Refusal> {
        let Some(value) = self.get("mode") else { return Ok(None) };
        serde_json::from_value(value.clone()).map(Some).map_err(|_| invalid("mode"))
    }
}

fn valid_id(value: &Value) -> Option<String> {
    let id = value.as_str()?;
    let ok = |b: u8| b.is_ascii_alphanumeric() || b"_.:-".contains(&b);
    ((1..=100).contains(&id.len()) && id.bytes().all(ok)).then(|| id.into())
}

/// Os ids dos anexos que o celular preparou com `/api/upload`.
pub fn attachment_id(id: &str) -> bool {
    id.len() == 12 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn attachments(args: &Args) -> Result<Vec<String>, Refusal> {
    let Some(value) = args.get("attachments") else { return Ok(Vec::new()) };
    let list =
        value.as_array().filter(|l| l.len() <= MAX_ATTACHMENTS).ok_or_else(|| invalid("attachments"))?;
    let id = |v: &Value| v.as_str().filter(|id| attachment_id(id)).map(str::to_owned);
    list.iter().map(|v| id(v).ok_or_else(|| invalid("attachments"))).collect()
}

pub fn parse(method: &str, args: &Value) -> Result<Call, Refusal> {
    let args = match args {
        Value::Null => Args(None),
        Value::Object(map) => Args(Some(map)),
        _ => return Err(Refusal::new(400, "Argumentos inválidos")),
    };
    if let Some(call) = quests::parse(method, &args)? {
        return Ok(Call::Quest(call));
    }
    Ok(match method {
        "stopTask" => {
            let task = args.text("taskId", 200)?.filter(|t| !t.trim().is_empty());
            Call::StopTask { chat: args.id("chatId")?, task: task.ok_or_else(|| invalid("taskId"))? }
        }
        "bootstrap" => Call::Bootstrap,
        // `refreshUsage` devolve o que já foi registrado: ainda não há leitura sob demanda.
        "usage" | "refreshUsage" => Call::Usage,
        "send" => {
            let (chat, attachments) = (args.id("chatId")?, attachments(&args)?);
            let text = args.text("text", MAX_TEXT)?.unwrap_or_default();
            if text.trim().is_empty() && attachments.is_empty() {
                return Err(Refusal::new(400, "Campo obrigatório: text"));
            }
            Call::Send { chat, text, attachments }
        }
        "attachmentData" => {
            let id = args.id("id")?;
            if !attachment_id(&id) {
                return Err(invalid("id"));
            }
            let full = args.flag("full")?.unwrap_or(false);
            Call::AttachmentData { chat: args.id("chatId")?, id, full }
        }
        "stop" => Call::Stop { chat: args.id("chatId")? },
        "answerPermission" => {
            let decision = match args.need("decision")?.as_str() {
                Some("once") => Decision::Once,
                Some("always") => Decision::Always,
                Some("deny") => Decision::Deny,
                _ => return Err(invalid("decision")),
            };
            Call::Answer { id: args.id("id")?, decision }
        }
        "createChat" => {
            args.need("provider")?;
            let provider = args.provider("provider")?.ok_or_else(|| invalid("provider"))?;
            let project = args.project()?;
            if args.flag("memory")? == Some(false) {
                return Err(Refusal::new(422, "Criar conversa sem memória só pelo computador."));
            }
            let model = args.text("model", MAX_MODEL)?.unwrap_or_default();
            Call::CreateChat { provider, model, mode: args.mode()?, project }
        }
        "updateChat" => Call::UpdateChat {
            chat: args.id("id")?,
            model: args.text("model", MAX_MODEL)?,
            mode: args.mode()?,
        },
        _ => return Err(Refusal::new(403, "Operação não permitida no controle remoto")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn everything_outside_the_list_is_forbidden() {
        for method in
            ["addProject", "openTerminal", "saveSettings", "deleteChat", "remoteStatus", "__proto__", ""]
        {
            assert_eq!(parse(method, &json!({})).unwrap_err().status, 403, "{method}");
        }
    }

    #[test]
    fn arguments_are_checked_and_bounded() {
        let status = |method, args| parse(method, &args).map(drop).map_err(|e| e.status);
        assert_eq!(status("send", json!({ "chatId": "../x", "text": "oi" })), Err(400));
        assert_eq!(status("send", json!({ "chatId": "c", "text": "  " })), Err(400));
        assert_eq!(status("send", json!({ "chatId": "c", "text": "a".repeat(MAX_TEXT + 1) })), Err(400));
        assert_eq!(status("send", json!({ "chatId": "c", "attachments": ["..\\..\\a"] })), Err(400));
        assert_eq!(
            status("send", json!({ "chatId": "c", "attachments": vec!["a".repeat(12); 11] })),
            Err(400)
        );
        assert_eq!(status("answerPermission", json!({ "id": "p", "decision": "yes" })), Err(400));
        assert_eq!(status("createChat", json!({ "provider": "gemini" })), Err(400));
        assert_eq!(status("updateChat", json!({ "id": "c", "mode": "root" })), Err(400));
        assert_eq!(status("usage", json!([1])), Err(400));
        let call = parse("updateChat", &json!({ "id": "c", "model": "m", "permissionRules": ["cmd:rm"] }));
        let Ok(Call::UpdateChat { model: Some(model), mode: None, .. }) = call else { panic!("não leu") };
        assert_eq!(model, "m");
    }
}
