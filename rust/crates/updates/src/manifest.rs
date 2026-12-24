//! O `latest.yml` de um Release: qual é o instalador e a soma que ele precisa ter.

use std::{fs::File, io, path::Path};

use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha512};

pub const FILE: &str = "latest.yml";

pub struct Manifest {
    pub version: String,
    pub path: String,
    sha512: String,
}

pub fn is_setup(name: &str) -> bool {
    // Um nome com barra sairia da pasta do download.
    name.starts_with("VeSTA-Setup-") && name.ends_with(".exe") && !name.contains(['/', '\\'])
}

pub fn read(text: &str) -> Result<Manifest> {
    // Só as chaves do primeiro nível: a lista `files` repete `sha512` com recuo.
    let pick = |key: &str| {
        let line = text.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(':'));
        line.map(|value| value.trim().trim_matches(['"', '\'']).to_owned())
    };
    let read = || Some(Manifest { version: pick("version")?, path: pick("path")?, sha512: pick("sha512")? });
    read().filter(|m| is_setup(&m.path)).context("O latest.yml da versão publicada é inválido")
}

impl Manifest {
    pub fn verify(&self, setup: &Path) -> Result<()> {
        let mut hash = Sha512::new();
        io::copy(&mut File::open(setup)?, &mut hash)?;
        if STANDARD.encode(hash.finalize()) != self.sha512 {
            bail!("O instalador baixado não confere com o publicado");
        }
        Ok(())
    }
}

/// Compara `1.2.3` por partes; um sufixo como `-alpha` não conta.
pub fn newer(candidate: &str, current: &str) -> bool {
    let parts =
        |v: &str| -> Vec<u32> { v.split(['.', '-', '+']).take(3).map(|n| n.parse().unwrap_or(0)).collect() };
    parts(candidate) > parts(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_installer_or_a_strange_path_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("setup.exe");
        std::fs::write(&file, "abc").unwrap();
        let sum = STANDARD.encode(Sha512::digest("abc"));
        let yml = |path: &str| {
            format!(
                "version: 1.2.0\nfiles:\n  - url: {path}\n    sha512: outra\npath: {path}\nsha512: {sum}\n"
            )
        };
        let manifest = read(&yml("VeSTA-Setup-1.2.0.exe")).unwrap();
        manifest.verify(&file).unwrap();
        std::fs::write(&file, "abd").unwrap();
        assert!(manifest.verify(&file).is_err());
        assert!(read(&yml("..\\VeSTA-Setup-1.exe")).is_err());
        assert!(newer("0.42.0", "0.41.9") && !newer("1.0.0", "1.0.0-alpha.1"));
    }
}
