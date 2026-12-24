//! Cada operação permitida vira pedidos ao hub.

use std::{io::Cursor, path::Path};

use serde_json::{Value, json};
use vesta_contract::{
    ai::{Connections, Mode, Provider},
    attachments::{AttachmentFolder, StageBytes, base64},
    chat::*,
    usage::GetUsage,
};

use crate::{
    allow::Call, approvals::Verdict, config::Device, quests, refusal::Refusal, server::Server, usage, view,
};

/// Imagens maiores que isto saem reduzidas no visualizador.
const RESIZE_OVER: usize = 3 * 512 * 1024;
const MAX_WIDTH: u32 = 1600;
const MAX_IMAGE: usize = 6 * 1024 * 1024;

/// Quem está pedindo, para a pergunta no computador.
pub struct Who<'a> {
    pub device: &'a Device,
    pub ip: &'a str,
}

/// Acesso completo pedido pelo celular só com um "sim" no computador.
pub async fn full_access(server: &Server, who: &Who<'_>, what: &str) -> Result<(), Refusal> {
    let message = format!("O aparelho \"{}\" ({}) quer dar acesso completo {what}.", who.device.name, who.ip);
    let detail = "No acesso completo a IA lê e altera arquivos e roda comandos sem pedir permissão a cada passo. Só \
                  autorize se foi você que fez esse pedido agora.";
    match server.core.approvals.ask(message, detail, "Dar acesso completo").await {
        // Revogado enquanto a pergunta esperava: o "sim" não vale mais.
        Verdict::Yes if server.core.device(&who.device.id).is_some() => Ok(()),
        Verdict::Yes => Err(Refusal::new(401, "Aparelho não autorizado")),
        Verdict::Timeout => {
            Err(Refusal::new(403, "O desktop não respondeu a tempo. O acesso completo não foi concedido."))
        }
        Verdict::No | Verdict::Busy => Err(Refusal::new(
            403,
            "O acesso completo foi recusado no desktop. Use o modo \"Pedir permissão\".",
        )),
    }
}

/// O chat, só se o celular pode vê-lo.
async fn chat_of(server: &Server, id: &str) -> Result<ChatHead, Refusal> {
    let chat = server.core.hub.ask(GetChat(id.into())).await?;
    if !view::visible(&chat) {
        return Err(Refusal::new(404, "Chat não encontrado"));
    }
    Ok(chat)
}

pub async fn run(server: &Server, who: Who<'_>, call: Call) -> Result<Value, Refusal> {
    let hub = &server.core.hub;
    let done = json!({ "ok": true });
    Ok(match call {
        Call::Bootstrap => {
            let state = server.snapshot().await?;
            let integrations = view::integrations(&hub.ask(Connections { refresh: false }).await?);
            json!({ "state": state, "integrations": integrations, "serverTime": vesta_contract::now() })
        }
        Call::Send { chat, text, attachments } => {
            chat_of(server, &chat).await?;
            hub.ask(SendMessage { chat, text, attachments }).await?;
            done
        }
        Call::Stop { chat } => {
            chat_of(server, &chat).await?;
            hub.ask(StopChat(chat)).await?;
            done
        }
        Call::StopTask { chat, task } => {
            chat_of(server, &chat).await?;
            // Sem a IA viva não há a quem pedir; o serviço aceitaria calado.
            let alive = hub.ask(Running).await?.contains(&chat)
                || hub.ask(FollowingChats).await?.iter().any(|f| f.chat == chat);
            if !alive {
                return Err(Refusal::new(422, "Esta tarefa não pode mais ser interrompida"));
            }
            hub.ask(StopTask { chat, task }).await?;
            done
        }
        Call::Quest(call) => quests::run(server, &who, call).await?,
        Call::Answer { id, decision } => {
            hub.ask(AnswerPermission { id, decision }).await?;
            done
        }
        Call::Usage => usage::summary(&hub.ask(GetUsage).await?, chrono::Local::now().date_naive()),
        Call::CreateChat { provider, model, mode, project } => {
            // Do celular a conversa nasce perguntando; o Drael não sabe perguntar, então só consulta.
            let safe = if provider == Provider::Drael { Mode::Read } else { Mode::Ask };
            let mode = mode.filter(|m| !(provider == Provider::Drael && *m == Mode::Ask)).unwrap_or(safe);
            if mode == Mode::Edit {
                full_access(server, &who, &format!("a um novo chat ({})", provider.name())).await?;
            }
            let new = CreateChat { provider, model, mode, project_id: project, ..Default::default() };
            let chat = hub.ask(new).await?;
            json!({ "chat": view::chat(&chat, Vec::new()) })
        }
        Call::UpdateChat { chat, model, mode } => {
            let head = chat_of(server, &chat).await?;
            if mode == Some(Mode::Edit) && head.mode != Mode::Edit {
                full_access(server, &who, &format!("ao chat \"{}\"", head.title)).await?;
            }
            hub.ask(UpdateChat { chat, model, mode, ..Default::default() }).await?;
            done
        }
        Call::AttachmentData { chat, id, full } => {
            chat_of(server, &chat).await?;
            let folder = hub.ask(AttachmentFolder(chat)).await?;
            tokio::task::spawn_blocking(move || image_data(Path::new(&folder), &id, full))
                .await
                .map_err(|e| anyhow::anyhow!("A leitura do anexo falhou: {e}"))??
        }
    })
}

/// Um arquivo do celular é preparado como os escolhidos no computador (mesmas validações e limites).
pub async fn upload(server: &Server, name: String, bytes: Vec<u8>) -> Result<Value, Refusal> {
    let attachment = server.core.hub.ask(StageBytes { name, bytes }).await?;
    Ok(view::attachment(&attachment))
}

fn mime_of(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

/// Só imagens, procuradas só na pasta do próprio chat. `id` já foi conferido (12 hexadecimais).
fn image_data(folder: &Path, id: &str, full: bool) -> Result<Value, Refusal> {
    let data = |mime: &str, bytes: &[u8]| json!({ "mime": mime, "data": base64(bytes) });
    let thumb = folder.join(format!("{id}.thumb.png"));
    if !full && thumb.is_file() {
        return Ok(data("image/png", &std::fs::read(thumb).map_err(anyhow::Error::from)?));
    }
    let prefix = format!("{id}-");
    let file = std::fs::read_dir(folder)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .find(|e| e.file_name().to_string_lossy().starts_with(&prefix) && e.path().is_file())
        .ok_or_else(|| Refusal::new(404, "O arquivo anexado não existe mais"))?;
    let bytes = std::fs::read(file.path()).map_err(anyhow::Error::from)?;
    let mime = mime_of(&bytes).ok_or_else(|| Refusal::new(422, "Este anexo não tem pré-visualização"))?;
    let (mime, bytes) = smaller(mime, bytes);
    if bytes.len() > MAX_IMAGE {
        return Err(Refusal::new(422, "Imagem grande demais para o celular. Abra no desktop."));
    }
    Ok(data(mime, &bytes))
}

fn smaller(mime: &'static str, bytes: Vec<u8>) -> (&'static str, Vec<u8>) {
    let format = match mime {
        "image/png" => image::ImageFormat::Png,
        "image/jpeg" => image::ImageFormat::Jpeg,
        _ => return (mime, bytes),
    };
    let Ok(img) = image::load_from_memory_with_format(&bytes, format) else { return (mime, bytes) };
    if img.width() <= MAX_WIDTH && bytes.len() <= RESIZE_OVER {
        return (mime, bytes);
    }
    let img = img.thumbnail(MAX_WIDTH, u32::MAX);
    let mut out = Cursor::new(Vec::new());
    match img.write_to(&mut out, format) {
        Ok(()) => (mime, out.into_inner()),
        Err(_) => (mime, bytes),
    }
}
