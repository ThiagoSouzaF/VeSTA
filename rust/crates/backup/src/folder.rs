//! A pasta de backups: listar e rodar. Só arquivos com os nomes que o VeSTA dá são apagados.

use std::{fs, path::Path, time::UNIX_EPOCH};

use anyhow::Result;
use vesta_contract::backup::BackupFile;

pub const PREFIX: &str = "VeSTA-backup-";

/// `VeSTA-backup-AAAA-MM-DD-HHMM[-N].zip` (ou `.vesta`, quando protegido).
fn is_ours(name: &str) -> bool {
    let Some(rest) = name.strip_prefix(PREFIX) else { return false };
    let Some((stem, "zip" | "vesta")) = rest.rsplit_once('.') else { return false };
    let parts: Vec<&str> = stem.split('-').collect();
    let sizes = [4, 2, 2, 4];
    (parts.len() == 4 || parts.len() == 5)
        && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        && parts.iter().zip(sizes).all(|(p, n)| p.len() == n)
}

pub fn list(folder: &Path) -> Result<Vec<BackupFile>> {
    if !folder.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_ours(&name) || !entry.file_type()?.is_file() {
            continue;
        }
        let meta = entry.metadata()?;
        let modified = meta.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default();
        out.push(BackupFile {
            path: entry.path(),
            encrypted: name.ends_with(".vesta"),
            size: meta.len(),
            modified_at: i64::try_from(modified.as_millis())?,
            name,
        });
    }
    out.sort_by(|a, b| (b.modified_at, &b.name).cmp(&(a.modified_at, &a.name)));
    Ok(out)
}

/// Guarda os `keep` mais recentes.
pub fn prune(folder: &Path, keep: usize) -> Result<()> {
    for old in list(folder)?.into_iter().skip(keep) {
        // Um arquivo preso por um sincronizador sai na próxima rodada.
        let _ = fs::remove_file(old.path);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_keeps_the_newest_and_never_touches_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let other =
            ["minha-planilha.zip", "VeSTA-backup-antigo.zip", "VeSTA-backup-2026-10-20-1200.zip.parcial"];
        for name in other {
            fs::write(dir.path().join(name), "x").unwrap();
        }
        for day in 0..5 {
            let file = dir.path().join(format!("VeSTA-backup-2026-10-2{day}-1200.zip"));
            fs::write(&file, "x").unwrap();
            let at = UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000 + day);
            fs::File::options().write(true).open(&file).unwrap().set_modified(at).unwrap();
        }
        prune(dir.path(), 3).unwrap();
        let left: Vec<String> = list(dir.path()).unwrap().into_iter().map(|f| f.name).collect();
        assert_eq!(left, [4, 3, 2].map(|d| format!("VeSTA-backup-2026-10-2{d}-1200.zip")));
        assert!(other.iter().all(|name| dir.path().join(name).exists()));
    }
}
