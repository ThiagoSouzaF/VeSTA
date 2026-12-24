//! Os segredos deste computador (senha do backup, chaves do Drive), sempre protegidos pelo DPAPI e fora do banco, para
//! nunca entrarem em um backup.

use std::{fs, path::Path};

use anyhow::{Context, Result};
use base64::{Engine, engine::general_purpose::STANDARD};

pub fn seal(value: &str) -> Result<String> {
    Ok(STANDARD.encode(vesta_proc::secret::protect(value.as_bytes())?))
}

pub fn unseal(sealed: &str) -> Result<String> {
    let bytes = STANDARD.decode(sealed).context("Segredo guardado ilegível")?;
    String::from_utf8(vesta_proc::secret::unprotect(&bytes)?).context("Segredo guardado ilegível")
}

/// Um segredo em um arquivo só dele. `None` é "não há"; um que não abre é erro, para o backup nunca sair sem a
/// proteção que a pessoa pediu.
pub fn read(file: &Path) -> Result<Option<String>> {
    match fs::read_to_string(file) {
        Ok(sealed) => unseal(sealed.trim()).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).context("Não deu para ler a senha guardada"),
    }
}

pub fn write(file: &Path, value: &str) -> Result<()> {
    crate::files::write_atomic(file, seal(value)?.as_bytes())
}

pub fn remove(file: &Path) -> Result<()> {
    match fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}
