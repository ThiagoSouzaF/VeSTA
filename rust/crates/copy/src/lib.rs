//! Uma cópia descartável de um projeto para quem confere o trabalho: acesso total lá, sem tocar na pasta da pessoa. As
//! pastas pesadas de pacotes não são copiadas: a cópia liga (junção) nas originais, e ao apagar as junções saem
//! primeiro, para nunca seguir até os originais.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use anyhow::{Result, bail};
use vesta_contract::new_id;

const PREFIX: &str = "vesta-judge-";
const LINKED: [&str; 4] = ["node_modules", ".venv", "venv", ".pnpm-store"];
const SKIPPED: [&str; 3] = [".cache", ".turbo", ".parcel-cache"];
const MAX_BYTES: u64 = 2_000_000_000;
const MAX_FILES: usize = 300_000;
const STALE: Duration = Duration::from_secs(6 * 3600);

/// Some do disco quando solta.
pub struct Copy {
    pub dir: PathBuf,
}

impl Drop for Copy {
    fn drop(&mut self) {
        remove(&self.dir);
    }
}

struct Plan {
    bytes: u64,
    files: usize,
    max_bytes: u64,
    links: Vec<(PathBuf, PathBuf)>,
}

fn copy_tree(from: &Path, to: &Path, plan: &mut Plan) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let name = entry.file_name().to_string_lossy().into_owned();
        if SKIPPED.contains(&name.as_str()) {
            continue;
        }
        if kind.is_symlink() {
            // Um link do projeto continua link; só pastas (junções) dão para recriar sem privilégio.
            if source.is_dir() {
                plan.links.push((fs::canonicalize(&source)?, target));
            }
        } else if kind.is_dir() && LINKED.contains(&name.as_str()) {
            plan.links.push((source, target));
        } else if kind.is_dir() {
            copy_tree(&source, &target, plan)?;
        } else {
            plan.files += 1;
            plan.bytes += entry.metadata()?.len();
            if plan.bytes > plan.max_bytes || plan.files > MAX_FILES {
                bail!("O projeto é grande demais para uma cópia descartável.");
            }
            fs::copy(&source, &target)?;
        }
    }
    Ok(())
}

fn make_limited(source: &Path, temp: &Path, max_bytes: u64) -> Result<Copy> {
    // Se algo falhar, o Drop apaga o que já foi copiado.
    let copy = Copy { dir: temp.join(format!("{PREFIX}{}", new_id())) };
    let mut plan = Plan { bytes: 0, files: 0, max_bytes, links: Vec::new() };
    copy_tree(source, &copy.dir, &mut plan)?;
    for (original, at) in plan.links {
        // Sem a junção quem confere só precisa instalar os pacotes de novo.
        let _ = junction::create(&original, &at);
    }
    Ok(copy)
}

pub fn make(source: &Path, temp: &Path) -> Result<Copy> {
    make_limited(source, temp, MAX_BYTES)
}

/// Tira os links (nunca o que eles apontam) e libera os arquivos só de leitura (os objetos do git).
fn prepare(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if meta.file_type().is_symlink() {
            if fs::remove_dir(&path).is_err() {
                let _ = fs::remove_file(&path);
            }
        } else if meta.is_dir() {
            prepare(&path);
        } else if meta.permissions().readonly() {
            let mut permissions = meta.permissions();
            // No Windows isto só tira o atributo "somente leitura".
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            let _ = fs::set_permissions(&path, permissions);
        }
    }
}

fn remove(dir: &Path) {
    prepare(dir);
    if let Err(e) = fs::remove_dir_all(dir)
        && e.kind() != io::ErrorKind::NotFound
    {
        eprintln!("Não deu para apagar a cópia {}: {e}", dir.display());
    }
}

/// Cópias deixadas por uma execução que não terminou.
pub fn remove_stale(temp: &Path) {
    for entry in fs::read_dir(temp).into_iter().flatten().flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| SystemTime::now().duration_since(at).ok())
            .is_some_and(|age| age >= STALE);
        let dir = entry.file_type().is_ok_and(|t| t.is_dir());
        if old && dir && entry.file_name().to_string_lossy().starts_with(PREFIX) {
            remove(&entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(file: &Path, text: &str) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    #[test]
    fn the_copy_links_packages_and_removing_it_keeps_the_originals() {
        let (project, temp) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let root = project.path();
        write(&root.join("src/app.js"), "ok");
        write(&root.join("node_modules/pkg/index.js"), "original");
        write(&root.join(".cache/x"), "x");

        let copy = make(root, temp.path()).unwrap();
        let dir = copy.dir.clone();
        assert!(fs::symlink_metadata(dir.join("node_modules")).unwrap().file_type().is_symlink());
        assert!(dir.join("node_modules/pkg/index.js").is_file() && !dir.join(".cache").exists());
        drop(copy);
        assert!(!dir.exists());
        assert_eq!(fs::read_to_string(root.join("node_modules/pkg/index.js")).unwrap(), "original");

        assert!(make_limited(root, temp.path(), 1).is_err(), "grande demais");
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0, "nada fica para trás");
    }
}
