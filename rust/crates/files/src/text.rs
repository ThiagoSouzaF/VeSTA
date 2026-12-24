//! Lê e grava um arquivo de texto. A gravação mantém BOM, codificação e quebras de linha, recusa quando o arquivo
//! mudou desde a leitura e é atômica (arquivo temporário na mesma pasta e troca de nome).

use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read, Write as _},
    path::Path,
};

use anyhow::{Context, Result, bail};
use vesta_contract::{
    files::{Encoding, TextFile, Written},
    new_id,
};

use crate::paths::resolve;

pub const MAX_BYTES: usize = 2 * 1024 * 1024;
const BOM: &[u8] = &[0xef, 0xbb, 0xbf];

struct Format {
    bom: bool,
    encoding: Encoding,
    crlf: bool,
}

/// Identifica o conteúdo. Só precisa valer enquanto o app está aberto.
fn version_of(bytes: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    format!("{}-{:016x}", bytes.len(), hasher.finish())
}

/// UTF-8 (com ou sem BOM) ou, se não der, Latin-1. O texto volta só com `\n`.
fn decode(bytes: &[u8]) -> (String, Format) {
    let bom = bytes.starts_with(BOM);
    let body = if bom { &bytes[BOM.len()..] } else { bytes };
    let (raw, encoding) = match std::str::from_utf8(body) {
        Ok(text) => (text.to_owned(), Encoding::Utf8),
        Err(_) => (body.iter().map(|&b| char::from(b)).collect(), Encoding::Latin1),
    };
    let windows = raw.matches("\r\n").count();
    let crlf = windows > raw.matches('\n').count() - windows;
    (raw.replace("\r\n", "\n"), Format { bom, encoding, crlf })
}

fn encode(text: &str, format: &Format) -> Vec<u8> {
    let mut body = text.replace("\r\n", "\n");
    if format.crlf {
        body = body.replace('\n', "\r\n");
    }
    // O que não cabe em Latin-1 leva o arquivo para UTF-8 em vez de perder caracteres.
    let latin = format.encoding == Encoding::Latin1 && body.chars().all(|c| u32::from(c) <= 0xff);
    let mut out = if format.bom { BOM.to_vec() } else { Vec::new() };
    if latin {
        out.extend(body.chars().map(|c| u32::from(c) as u8));
    } else {
        out.extend_from_slice(body.as_bytes());
    }
    out
}

/// O conteúdo do arquivo, `None` se ele não existe.
fn load(file: &Path) -> Result<Option<Vec<u8>>> {
    match fs::metadata(file) {
        Ok(meta) if !meta.is_file() => bail!("Isto não é um arquivo"),
        Ok(meta) if meta.len() > MAX_BYTES as u64 => {
            bail!("Arquivo grande demais para abrir aqui (limite de 2 MB)")
        }
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => bail!("Não foi possível abrir o arquivo"),
    }
    let mut bytes = Vec::new();
    let file = fs::File::open(file).context("Não foi possível abrir o arquivo")?;
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

pub fn read(root: &Path, rel: &str) -> Result<TextFile> {
    let file = resolve(root, rel)?;
    let bytes = load(&file.abs)?.context("O arquivo não existe mais")?;
    if bytes[..bytes.len().min(8000)].contains(&0) {
        bail!("Este arquivo é binário e não pode ser aberto como texto");
    }
    let (text, format) = decode(&bytes);
    Ok(TextFile {
        path: file.rel,
        text,
        bom: format.bom,
        encoding: format.encoding,
        crlf: format.crlf,
        version: version_of(&bytes),
        size: bytes.len() as u64,
    })
}

/// `version` é a que veio na leitura (`None` para um arquivo novo). Diferença é conflito, não erro.
pub fn write(root: &Path, rel: &str, text: &str, version: Option<&str>) -> Result<Written> {
    if text.len() > MAX_BYTES {
        bail!("Texto grande demais para salvar aqui (limite de 2 MB)");
    }
    let file = resolve(root, rel)?;
    if file.rel.is_empty() {
        bail!("Escolha um arquivo");
    }
    let old = load(&file.abs)?;
    let current = old.as_deref().map(version_of);
    if current.as_deref() != version {
        return Ok(Written::Conflict { version: current });
    }
    let format = match &old {
        Some(bytes) => decode(bytes).1,
        None => Format { bom: false, encoding: Encoding::Utf8, crlf: false },
    };
    let folder = file.abs.parent().filter(|d| d.is_dir()).context("A pasta do arquivo não existe")?;
    let bytes = encode(text, &format);
    let temp = folder.join(format!(".{}.vesta-tmp", new_id()));
    let saved = fs::File::create_new(&temp)
        .and_then(|mut f| f.write_all(&bytes))
        .and_then(|()| fs::rename(&temp, &file.abs));
    if saved.is_err() {
        let _ = fs::remove_file(&temp);
        bail!("Não foi possível salvar o arquivo");
    }
    Ok(Written::Saved { version: version_of(&bytes), size: bytes.len() as u64 })
}
