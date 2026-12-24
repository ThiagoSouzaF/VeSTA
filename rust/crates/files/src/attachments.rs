//! Os anexos no disco: cópia, miniatura, mudança para a pasta do chat no envio e limpeza.
//!   attachments/_staging/<id>-<nome>   escolhido, ainda não enviado
//!   attachments/<chat>/<id>-<nome>     enviado (+ <id>.thumb.png para png e jpeg)

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use anyhow::{Context, Result, bail};
use vesta_contract::{
    attachments::{Attachment, AttachmentKind, MAX_COUNT, MAX_DOCUMENT, Staged, classify, sanitize_name},
    new_id,
};

const STAGING: &str = "_staging";
const MAX_STAGED: usize = 120;
const STAGE_TTL: Duration = Duration::from_secs(24 * 3600);
const HEAD: u64 = 8192;
const ID_LEN: usize = 12;
const THUMB_WIDTH: u32 = 320;

#[derive(Clone)]
pub struct Vault {
    root: PathBuf,
}

fn valid_id(id: &str) -> bool {
    id.len() == ID_LEN && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn valid_chat(chat: &str) -> bool {
    let chars = chat.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    chars && (1..=100).contains(&chat.len()) && !chat.eq_ignore_ascii_case(STAGING)
}

fn find(folder: &Path, id: &str) -> Option<PathBuf> {
    if !valid_id(id) {
        return None;
    }
    let prefix = format!("{id}-");
    let items = fs::read_dir(folder).ok()?.flatten();
    items.map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&prefix)))
}

fn thumb_of(file: &Path) -> PathBuf {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    file.with_file_name(format!("{}.thumb.png", name.split('-').next().unwrap_or_default()))
}

/// Lê o arquivo de verdade, sem confiar no que foi dito sobre ele.
fn describe(file: &Path, id: &str) -> Result<Attachment> {
    let stored = file.file_name().unwrap_or_default().to_string_lossy();
    let name = stored.get(ID_LEN + 1..).context("Anexo com nome inválido")?.to_owned();
    let size = fs::metadata(file)?.len();
    let mut head = Vec::new();
    fs::File::open(file)?.take(HEAD).read_to_end(&mut head)?;
    let info = classify(&name, &head, size)?;
    Ok(Attachment {
        id: id.into(),
        name,
        kind: info.kind,
        mime: info.mime.into(),
        size,
        path: file.to_string_lossy().into_owned(),
        ..Attachment::default()
    })
}

/// Sem miniatura o anexo continua valendo, por isso nenhuma falha aqui é erro.
fn thumbnail(att: &mut Attachment) {
    if att.kind != AttachmentKind::Image || !matches!(att.mime.as_str(), "image/png" | "image/jpeg") {
        return;
    }
    let file = Path::new(&att.path);
    let Ok(img) = image::open(file) else { return };
    let small = if img.width() > THUMB_WIDTH { img.thumbnail(THUMB_WIDTH, u32::MAX) } else { img.clone() };
    if small.save(thumb_of(file)).is_ok() {
        (att.thumb, att.width, att.height) = (true, Some(img.width()), Some(img.height()));
    }
}

impl Vault {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn staging(&self) -> PathBuf {
        self.root.join(STAGING)
    }

    pub fn chat_dir(&self, chat: &str) -> Result<PathBuf> {
        if !valid_chat(chat) {
            bail!("Conversa inválida");
        }
        Ok(self.root.join(chat))
    }

    /// Reserva o lugar de um anexo novo na área de espera.
    fn reserve(&self, name: &str) -> Result<(String, PathBuf)> {
        let staging = self.staging();
        fs::create_dir_all(&staging)?;
        if fs::read_dir(&staging)?.count() > MAX_STAGED {
            bail!("Há anexos demais aguardando envio. Envie ou remova alguns.");
        }
        let id = new_id().replace('-', "")[..ID_LEN].to_owned();
        let file = staging.join(format!("{id}-{}", sanitize_name(name)));
        Ok((id, file))
    }

    /// Valida a cópia, e não a origem: um arquivo que mudou no meio não passa.
    fn finish(file: &Path, id: &str) -> Result<Attachment> {
        match describe(file, id) {
            Ok(mut att) => {
                thumbnail(&mut att);
                Ok(att)
            }
            Err(e) => {
                let _ = fs::remove_file(file);
                Err(e)
            }
        }
    }

    fn stage_path(&self, source: &str) -> Result<Attachment> {
        let source = Path::new(source);
        let meta = fs::metadata(source).context("Não foi possível ler o arquivo escolhido")?;
        if !meta.is_file() {
            bail!("Escolha um arquivo (não uma pasta)");
        }
        let name = source.file_name().unwrap_or_default().to_string_lossy();
        if meta.len() > MAX_DOCUMENT {
            bail!("\"{}\" passa do limite de tamanho", sanitize_name(&name));
        }
        let (id, file) = self.reserve(&name)?;
        fs::copy(source, &file).context("Não foi possível anexar o arquivo")?;
        Self::finish(&file, &id)
    }

    pub fn stage_paths(&self, paths: &[String]) -> Staged {
        let mut staged = Staged::default();
        for path in paths.iter().take(MAX_COUNT) {
            match self.stage_path(path) {
                Ok(att) => staged.attachments.push(att),
                Err(e) => staged.errors.push(e.to_string()),
            }
        }
        staged
    }

    pub fn stage_bytes(&self, name: &str, bytes: &[u8]) -> Result<Attachment> {
        if bytes.len() as u64 > MAX_DOCUMENT {
            bail!("O arquivo passa do limite de tamanho");
        }
        let (id, file) = self.reserve(name)?;
        fs::write(&file, bytes).context("Não foi possível anexar o arquivo")?;
        Self::finish(&file, &id)
    }

    pub fn discard(&self, id: &str) -> Result<bool> {
        let Some(file) = find(&self.staging(), id) else { return Ok(false) };
        fs::remove_file(&file)?;
        let _ = fs::remove_file(thumb_of(&file));
        Ok(true)
    }

    pub fn commit(&self, chat: &str, ids: &[String]) -> Result<Vec<Attachment>> {
        let folder = self.chat_dir(chat)?;
        let mut unique: Vec<&String> = Vec::new();
        ids.iter().for_each(|id| {
            if !unique.contains(&id) {
                unique.push(id)
            }
        });
        if unique.len() > MAX_COUNT {
            bail!("No máximo {MAX_COUNT} anexos por mensagem");
        }
        // Todos validados de novo antes de mover o primeiro.
        let found = unique
            .iter()
            .map(|id| {
                let file = find(&self.staging(), id)
                    .context("Um anexo não está mais disponível. Anexe o arquivo de novo.")?;
                describe(&file, id)
            })
            .collect::<Result<Vec<_>>>()?;
        fs::create_dir_all(&folder)?;
        found
            .into_iter()
            .map(|mut att| {
                let from = PathBuf::from(&att.path);
                let to = folder.join(from.file_name().context("Anexo com nome inválido")?);
                fs::rename(&from, &to)?;
                att.path = to.to_string_lossy().into_owned();
                if fs::rename(thumb_of(&from), thumb_of(&to)).is_ok() {
                    att.thumb = true;
                    if let Ok((width, height)) = image::image_dimensions(&to) {
                        (att.width, att.height) = (Some(width), Some(height));
                    }
                }
                Ok(att)
            })
            .collect()
    }

    /// Um anexo enviado, procurado só dentro da pasta do próprio chat.
    pub fn file_of(&self, chat: &str, id: &str) -> Result<PathBuf> {
        find(&self.chat_dir(chat)?, id).context("O arquivo anexado não existe mais")
    }

    pub fn remove_chat(&self, chat: &str) -> Result<bool> {
        let Ok(folder) = self.chat_dir(chat) else { return Ok(false) };
        if !folder.is_dir() {
            return Ok(false);
        }
        fs::remove_dir_all(folder).context("Não foi possível apagar os anexos")?;
        Ok(true)
    }

    /// O que foi preparado e ninguém enviou em um dia sai.
    pub fn sweep(&self, now: SystemTime) -> Result<usize> {
        let Ok(items) = fs::read_dir(self.staging()) else { return Ok(0) };
        let old = items.flatten().filter(|e| {
            let modified = e.metadata().and_then(|m| m.modified());
            modified.is_ok_and(|m| now.duration_since(m).is_ok_and(|age| age > STAGE_TTL))
        });
        Ok(old.filter(|e| fs::remove_file(e.path()).is_ok()).count())
    }

    /// As pastas de chats que não existem mais.
    pub fn prune(&self, chats: &[String]) -> Result<usize> {
        let Ok(items) = fs::read_dir(&self.root) else { return Ok(0) };
        let mut removed = 0;
        for item in items.flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            if !chats.contains(&name) && self.remove_chat(&name)? {
                removed += 1;
            }
        }
        Ok(removed)
    }
}
