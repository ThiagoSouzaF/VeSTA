//! Caminhos e arquivos: nomes que funcionam em qualquer lugar e nada que escape da pasta.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

/// Nome em ASCII, minúsculo e com traços (Windows, Drive, celular).
pub fn slug(text: &str, max: usize) -> String {
    use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
    let mut out = String::new();
    for c in text.nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let cut: String = out.trim_end_matches('-').chars().take(max).collect();
    if cut.is_empty() { "sem-titulo".into() } else { cut }
}

/// Um nome de entrada (com `/`) que só pode cair dentro da pasta de destino.
pub fn safe(name: &str) -> bool {
    !name.contains(['\\', ':', '\0'])
        && name.split('/').all(|part| !part.is_empty() && !part.ends_with(['.', ' ']))
}

/// Os arquivos de `root` como (caminho relativo com `/`, caminho real). Links e junções ficam de fora, para não levar
/// nada de fora da pasta.
pub fn walk(root: &Path, skip: &dyn Fn(&str) -> bool) -> Result<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    let mut pending = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        if !dir.is_dir() {
            continue;
        }
        for entry in fs::read_dir(&dir).with_context(|| format!("Não deu para ler {}", dir.display()))? {
            let entry = entry?;
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            let kind = entry.file_type()?;
            if skip(&name) || kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                pending.push((entry.path(), format!("{name}/")));
            } else {
                out.push((name, entry.path()));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Grava ao lado e renomeia, para ninguém ler um arquivo pela metade.
pub fn write_atomic(file: &Path, data: &[u8]) -> Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut part = file.as_os_str().to_owned();
    part.push(".tmp");
    fs::write(&part, data)?;
    fs::rename(&part, file).with_context(|| format!("Não deu para gravar {}", file.display()))
}

pub fn remove_dir(dir: &Path) -> Result<()> {
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("Não deu para apagar {}", dir.display()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_plain_and_nothing_escapes() {
        assert_eq!(slug("Ação: café / “teste”?", 60), "acao-cafe-teste");
        assert_eq!(slug("", 60), "sem-titulo");
        assert!(safe("anexos/c1/foto.png"));
        for bad in ["../x", "a/../x", "a/.. /x", "/x", "C:/x", "a\\x", "a//x"] {
            assert!(!safe(bad), "{bad}");
        }
    }
}
