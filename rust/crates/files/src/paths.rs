//! Transforma um caminho relativo vindo da tela num caminho que garantidamente fica dentro da raiz.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Result, anyhow, bail};

pub struct Resolved {
    /// Caminho real (atalhos já seguidos), dentro da raiz.
    pub abs: PathBuf,
    /// O caminho pedido, limpo e com `/`.
    pub rel: String,
}

fn refuse(why: &str) -> anyhow::Error {
    anyhow!("Caminho recusado: {why}")
}

fn is_reserved(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or_default().trim_end().to_lowercase();
    if matches!(stem.as_str(), "con" | "prn" | "aux" | "nul" | "conin$" | "conout$") {
        return true;
    }
    let port = stem.strip_prefix("com").or_else(|| stem.strip_prefix("lpt"));
    port.is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
}

/// Só o texto do caminho: nada de absoluto, unidade, UNC, `..`, stream alternativo (`:`) ou nome do Windows.
fn segments(rel: &str) -> Result<Vec<&str>> {
    if rel.encode_utf16().count() > 1000 {
        return Err(refuse("caminho longo demais"));
    }
    if rel.starts_with(['/', '\\']) || Path::new(rel).is_absolute() {
        return Err(refuse("só caminhos relativos ao projeto"));
    }
    let parts: Vec<&str> = rel.split(['/', '\\']).filter(|s| !s.is_empty() && *s != ".").collect();
    for part in &parts {
        if *part == ".." {
            return Err(refuse("sai da pasta do projeto"));
        }
        if part.chars().any(|c| "<>:\"|?*".contains(c) || c < ' ') {
            return Err(refuse("nome com caractere inválido"));
        }
        if part.ends_with(['.', ' ']) {
            return Err(refuse("nome inválido no Windows"));
        }
        if is_reserved(part) {
            return Err(refuse("nome reservado do Windows"));
        }
    }
    Ok(parts)
}

/// O caminho real do ancestral mais fundo que existe, mais o final que ainda não existe (um arquivo a criar).
fn real_with_tail(path: &Path) -> Result<PathBuf> {
    let mut tail = Vec::new();
    let mut current = path;
    loop {
        match fs::canonicalize(current) {
            Ok(mut real) => {
                real.extend(tail.iter().rev());
                return Ok(real);
            }
            Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => {}
            Err(_) => return Err(refuse("caminho indisponível")),
        }
        // Um atalho quebrado não "não existe": gravar através dele criaria o arquivo no destino, talvez fora.
        if fs::symlink_metadata(current).is_ok_and(|m| m.is_symlink()) {
            return Err(refuse("o caminho sai da pasta do projeto por um atalho"));
        }
        let (Some(up), Some(name)) = (current.parent(), current.file_name()) else {
            return Err(refuse("caminho indisponível"));
        };
        tail.push(name.to_owned());
        current = up;
    }
}

/// `rel` dentro de `root` (vazio é a própria raiz). Atalhos e junções que saem da raiz são recusados.
pub fn resolve(root: &Path, rel: &str) -> Result<Resolved> {
    let parts = segments(rel)?;
    let Ok(root) = fs::canonicalize(root) else { bail!("A pasta do projeto não está disponível") };
    let mut joined = root.clone();
    joined.extend(&parts);
    let abs = real_with_tail(&joined)?;
    if !abs.starts_with(&root) {
        return Err(refuse("o caminho sai da pasta do projeto por um atalho"));
    }
    Ok(Resolved { abs, rel: parts.join("/") })
}
