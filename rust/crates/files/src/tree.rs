//! Lista uma pasta por vez para a árvore e procura arquivos por nome.

use std::{cmp::Ordering, collections::VecDeque, fs, path::Path, time::UNIX_EPOCH};

use anyhow::{Result, bail};
use vesta_contract::files::{Entry, Found, Listing};

use crate::paths::resolve;

pub const MAX_ENTRIES: usize = 2000;
const MAX_FOUND: usize = 200;
const MAX_VISITED: usize = 20_000;
const HIDDEN: &str = ".git";
const HEAVY: [&str; 7] = ["node_modules", "dist", "build", ".venv", "venv", "__pycache__", "target"];

/// Pastas primeiro; nomes sem diferenciar maiúsculas e com os números em ordem de valor.
fn by_kind(a: &Entry, b: &Entry) -> Ordering {
    b.dir.cmp(&a.dir).then_with(|| natural(&a.name.to_lowercase(), &b.name.to_lowercase()))
}

fn natural(mut a: &str, mut b: &str) -> Ordering {
    let digits = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    loop {
        let (x, y) = (digits(a), digits(b));
        if x > 0 && y > 0 {
            let (n, m) = (a[..x].trim_start_matches('0'), b[..y].trim_start_matches('0'));
            match n.len().cmp(&m.len()).then_with(|| n.cmp(m)) {
                Ordering::Equal => (a, b) = (&a[x..], &b[y..]),
                order => return order,
            }
            continue;
        }
        let (mut left, mut right) = (a.chars(), b.chars());
        match (left.next(), right.next()) {
            (Some(c), Some(d)) if c == d => (a, b) = (left.as_str(), right.as_str()),
            (c, d) => return c.cmp(&d),
        }
    }
}

fn child(parent: &str, name: &str) -> String {
    if parent.is_empty() { name.into() } else { format!("{parent}/{name}") }
}

pub fn list(root: &Path, rel: &str) -> Result<Listing> {
    let folder = resolve(root, rel)?;
    if folder.abs.is_file() {
        bail!("Isto não é uma pasta");
    }
    let Ok(found) = fs::read_dir(&folder.abs) else { bail!("Não foi possível abrir a pasta") };
    let mut entries = Vec::new();
    for item in found.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        let Ok(kind) = item.file_type() else { continue };
        if name == HIDDEN {
            continue;
        }
        let path = child(&folder.rel, &name);
        let (mut dir, mut blocked) = (kind.is_dir(), false);
        // Um atalho só é seguido se continuar dentro da raiz.
        if kind.is_symlink() {
            match resolve(root, &path).and_then(|r| Ok(fs::metadata(r.abs)?)) {
                Ok(target) => dir = target.is_dir(),
                Err(_) => blocked = true,
            }
        }
        entries.push(Entry { name, path, dir, size: 0, modified: 0, heavy: false, blocked });
    }
    entries.sort_by(by_kind);
    let total = entries.len();
    entries.truncate(MAX_ENTRIES);
    // Tamanho e data só do que vai aparecer.
    for entry in &mut entries {
        entry.heavy = entry.dir && HEAVY.contains(&entry.name.as_str());
        if entry.blocked {
            continue;
        }
        let Ok(meta) = fs::metadata(folder.abs.join(&entry.name)) else { continue };
        entry.size = if entry.dir { 0 } else { meta.len() };
        let since = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        entry.modified = since.map_or(0, |d| d.as_millis() as i64);
    }
    Ok(Listing { no_project: false, path: folder.rel, entries, truncated: total > MAX_ENTRIES, total })
}

/// Em largura, para o que está perto da raiz aparecer primeiro. Não entra em atalhos, `.git` nem pastas pesadas.
pub fn search(root: &Path, query: &str) -> Result<Found> {
    let query = query.trim().replace('\\', "/").to_lowercase();
    let mut found = Found::default();
    if query.is_empty() {
        return Ok(found);
    }
    let mut queue = VecDeque::from([(resolve(root, "")?.abs, String::new())]);
    let mut visited = 0;
    while let Some((folder, rel)) = queue.pop_front() {
        // Uma pasta sem permissão não derruba a busca.
        let Ok(items) = fs::read_dir(folder) else { continue };
        for item in items.flatten() {
            visited += 1;
            if visited > MAX_VISITED || found.paths.len() >= MAX_FOUND {
                found.truncated = true;
                return Ok(found);
            }
            let name = item.file_name().to_string_lossy().into_owned();
            let Ok(kind) = item.file_type() else { continue };
            let path = child(&rel, &name);
            if kind.is_dir() {
                if name != HIDDEN && !HEAVY.contains(&name.as_str()) {
                    queue.push_back((item.path(), path));
                }
            } else if kind.is_file() && path.to_lowercase().contains(&query) {
                found.paths.push(path);
            }
        }
    }
    Ok(found)
}
