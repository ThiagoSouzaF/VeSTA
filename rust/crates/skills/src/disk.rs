//! Arquivos das bibliotecas: caminhos que não escapam da pasta, gravação atômica e troca de pasta num passo.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

/// Um caminho relativo de dentro de uma skill, ou `None` se sairia da pasta.
pub fn safe_rel(rel: &str) -> Option<String> {
    let rel = rel.replace('\\', "/");
    let rel = rel.trim_start_matches('/');
    // O Windows ignora ponto e espaço no fim do nome: ".. " viraria "..".
    let bad =
        |p: &str| p.is_empty() || p.ends_with(['.', ' ']) || p.contains([':', '*', '?', '"', '<', '>', '|']);
    (!rel.is_empty() && !rel.split('/').any(bad)).then(|| rel.to_owned())
}

pub fn read_text(file: &Path) -> Result<String> {
    let bytes = fs::read(file).with_context(|| format!("Não deu para ler {}", file.display()))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn write(file: &Path, data: &[u8]) -> Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(file, data).with_context(|| format!("Não deu para gravar {}", file.display()))
}

/// Lê uma ficha (`skill.json`, `system.json`). O app antigo gravava `null` onde aqui vale o padrão.
pub fn read_json<T: serde::de::DeserializeOwned>(file: &Path) -> Result<T> {
    let mut fields: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&read_text(file)?)?;
    fields.retain(|_, value| !value.is_null());
    Ok(serde_json::from_value(fields.into())?)
}

pub fn write_json<T: serde::Serialize>(file: &Path, value: &T) -> Result<()> {
    let tmp = file.with_extension("tmp");
    write(&tmp, &serde_json::to_vec_pretty(value)?)?;
    Ok(fs::rename(&tmp, file)?)
}

/// Grava os arquivos cujo caminho fica dentro de `dir`; os outros são ignorados.
pub fn write_files<'a>(dir: &Path, files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Result<()> {
    for (path, data) in files {
        if let Some(rel) = safe_rel(path) {
            write(&dir.join(rel), data)?;
        }
    }
    Ok(())
}

/// Os arquivos abaixo de `dir` (caminhos relativos com "/", em ordem). Links não são seguidos.
pub fn walk(dir: &Path) -> Vec<String> {
    fn go(dir: &Path, prefix: &str, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if kind.is_dir() {
                go(&entry.path(), &format!("{name}/"), out);
            } else if kind.is_file() {
                out.push(name);
            }
        }
    }
    let mut out = Vec::new();
    go(dir, "", &mut out);
    out.sort();
    out
}

pub fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut out: Vec<PathBuf> =
        entries.filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
    out.sort();
    out
}

pub fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn remove_dir(dir: &Path) -> Result<()> {
    if dir.exists() {
        fs::remove_dir_all(dir).with_context(|| format!("Não deu para apagar {}", dir.display()))?;
    }
    Ok(())
}

/// Monta a pasta nova ao lado e troca num passo: uma queda no meio deixa a antiga ou a nova, nunca uma mistura.
pub fn replace_dir(dir: &Path, build: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let tmp = dir.with_extension("novo");
    remove_dir(&tmp)?;
    fs::create_dir_all(&tmp)?;
    build(&tmp)?;
    remove_dir(dir)?;
    Ok(fs::rename(&tmp, dir)?)
}
