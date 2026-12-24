//! Lê um backup (novo ou do app Electron) e prepara `restore-pending/`, sem tocar no que está em uso.

use std::{
    fs::{self, File},
    io::{self, BufReader, Read, Seek},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use flate2::read::GzDecoder;
use serde::{Deserialize, de::IgnoredAny};
use vesta_contract::backup::Manifest;
use vesta_store::Store;
use zip::ZipArchive;

use crate::{archive, crypto, files};

pub const PENDING: &str = "restore-pending";
pub const READY: &str = "pronto.json";

/// Um backup aberto; o protegido é decifrado para um temporário na pasta de dados, apagado ao soltar.
pub struct Opened {
    zip: ZipArchive<BufReader<File>>,
    pub manifest: Manifest,
    _plain: Option<tempfile::NamedTempFile>,
}

pub fn open(file: &Path, data_dir: &Path, password: Option<&str>) -> Result<Opened> {
    let mut input = File::open(file).with_context(|| format!("Não deu para abrir {}", file.display()))?;
    let mut head = [0u8; 9];
    let encrypted = input.read_exact(&mut head).is_ok() && &head == crypto::MAGIC;
    input.rewind()?;
    let plain = if encrypted {
        let password = password.context(crypto::PasswordError::Needed)?;
        let mut plain = tempfile::Builder::new().prefix("abrindo-").tempfile_in(data_dir)?;
        crypto::decrypt(&mut BufReader::new(input), plain.as_file_mut(), password)?;
        input = plain.reopen()?;
        Some(plain)
    } else {
        None
    };
    let mut zip =
        ZipArchive::new(BufReader::new(input)).context("Este arquivo não é um backup do VeSTA válido")?;
    let manifest: Manifest = {
        let entry =
            zip.by_name("restaurar/manifesto.json").context("Este arquivo não é um backup do VeSTA")?;
        serde_json::from_reader(entry).context("O manifesto do backup está ilegível")?
    };
    if manifest.format > archive::FORMAT {
        bail!("Backup feito por uma versão mais nova do VeSTA: atualize o app");
    }
    Ok(Opened { zip, manifest, _plain: plain })
}

/// Extrai `restaurar/` para `restore-pending/` e devolve o que não deu para trazer. Falta o [`commit`].
pub fn stage(backup: &mut Opened, data_dir: &Path) -> Result<Vec<String>> {
    let dir = data_dir.join(PENDING);
    files::remove_dir(&dir)?;
    // Sempre existe: anexos que não estão no backup também saem da pasta atual.
    fs::create_dir_all(dir.join("anexos"))?;
    for i in 0..backup.zip.len() {
        let mut entry = backup.zip.by_index(i).context("O backup está corrompido")?;
        let Some(name) = entry.name().strip_prefix("restaurar/").map(str::to_owned) else { continue };
        if entry.is_dir() || !files::safe(&name) || name == READY {
            continue;
        }
        let target = dir.join(&name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        io::copy(&mut entry, &mut File::create(&target)?).context("O backup está corrompido")?;
    }
    let mut warnings = prepare_database(&dir)?;
    let tarball = dir.join("ai-memory.tar.gz");
    if tarball.exists() {
        if let Err(e) = untar(&tarball, &dir.join("memoria")) {
            files::remove_dir(&dir.join("memoria"))?;
            warnings.push(format!("Memória: {e:#}"));
        }
        fs::remove_file(tarball)?;
    }
    Ok(warnings)
}

/// Deixa o `vesta.db` pronto: o do backup, ou o importado do `vesta.json` do app Electron.
fn prepare_database(dir: &Path) -> Result<Vec<String>> {
    #[derive(Deserialize)]
    struct Legacy {
        chats: Option<Vec<IgnoredAny>>,
    }
    let (db, json) = (dir.join(archive::DB), dir.join("vesta.json"));
    let mut warnings = Vec::new();
    if !db.exists() {
        let file = File::open(&json).context("O backup está incompleto: faltam os dados do app")?;
        let legacy: Legacy = serde_json::from_reader(BufReader::new(file))
            .context("O backup está incompleto: os dados do app estão ilegíveis")?;
        if legacy.chats.is_none() {
            bail!("O backup está incompleto: faltam as conversas");
        }
        let store = Store::open(&db)?;
        warnings = vesta_store::import(&store, &json)?.map(|done| done.skipped).unwrap_or_default();
    }
    let store = Store::open(&db).context("O backup está incompleto: o banco não abre")?;
    store.chats().context("O backup está incompleto: faltam as conversas")?;
    // Para um `vesta.json` antigo na pasta de dados não ser importado por cima do que voltou.
    store.save_record("imported", &true)?;
    if json.exists() {
        fs::remove_file(json)?;
    }
    Ok(warnings)
}

/// A cópia da memória feita pelo servidor AI Memory (backups do app Electron).
fn untar(tarball: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    let mut archive = tar::Archive::new(GzDecoder::new(BufReader::new(File::open(tarball)?)));
    for entry in archive.entries()? {
        let mut entry = entry?;
        let kind = entry.header().entry_type();
        if kind.is_file() || kind.is_dir() {
            entry.unpack_in(to)?;
        }
    }
    Ok(())
}

/// Escrito por último: uma pasta extraída pela metade nunca é aplicada.
pub fn commit(data_dir: &Path, from: &Path, manifest: &Manifest) -> Result<()> {
    let ready = Ready { from: from.to_path_buf(), created_at: manifest.created_at };
    files::write_atomic(&data_dir.join(PENDING).join(READY), &serde_json::to_vec(&ready)?)
}

#[derive(serde::Serialize, Deserialize)]
pub struct Ready {
    pub from: PathBuf,
    pub created_at: i64,
}
