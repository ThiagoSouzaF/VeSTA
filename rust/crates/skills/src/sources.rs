//! De onde uma skill vem neste computador: texto colado, um arquivo ou pasta, ou a pasta de outra IA. Cada uma vira
//! um candidato, no mesmo formato do que vem do GitHub. Nada é executado.

use std::{fs, path::Path, sync::LazyLock};

use anyhow::{Result, bail};
use regex::Regex;
use vesta_contract::skills::Source;

use crate::{
    disk,
    format::{self, MAX_FILE_BYTES, MAX_FILES, MAX_TOTAL_BYTES},
    native,
};

#[derive(Clone, Default)]
pub struct FileRef {
    pub path: String,
    /// `None` enquanto um arquivo do GitHub não foi baixado.
    pub text: Option<String>,
    pub repo_path: String,
    pub size: u64,
}

#[derive(Clone, Default)]
pub struct Candidate {
    pub name: String,
    pub description: String,
    pub text: String,
    pub files: Vec<FileRef>,
    pub skipped: Vec<String>,
    pub has_scripts: bool,
    pub source: Source,
    /// (dono, repositório, ref) para baixar os arquivos de apoio das skills escolhidas.
    pub fetch: Option<(String, String, String)>,
}

impl Candidate {
    /// Os arquivos de apoio já lidos.
    pub fn loaded(&self) -> Vec<(String, String)> {
        self.files.iter().filter_map(|f| Some((f.path.clone(), f.text.clone()?))).collect()
    }
}

static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^#\s+(.+)$").expect("regex fixa"));

fn source(kind: &str, label: &str) -> Source {
    Source { kind: kind.into(), label: label.into(), ..Default::default() }
}

/// Texto sem cabeçalho pega o nome do primeiro título.
pub fn from_text(text: &str, kind: &str) -> Result<Candidate> {
    let src = text.trim();
    if src.chars().count() < 20 {
        bail!("Cole o conteúdo da skill (o texto do SKILL.md).");
    }
    let parsed = format::parse(src);
    let heading = HEADING.captures(&parsed.body).map(|c| c[1].to_owned()).unwrap_or_default();
    let mut name = format::skill_name(parsed.get("name"), &heading);
    if name.is_empty() {
        name = "minha-skill".into();
    }
    Ok(Candidate {
        name,
        description: format::clip(parsed.get("description"), 600),
        text: src.to_owned(),
        source: source(kind, "Criadas por você"),
        ..Default::default()
    })
}

fn collect(root: &Path, prefix: &str, out: &mut Candidate, total: &mut u64) -> Result<()> {
    let mut entries: Vec<_> = fs::read_dir(root.join(prefix))?.collect::<std::io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let kind = entry.file_type()?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = format!("{prefix}{name}");
        // Um link poderia trazer qualquer arquivo do computador: fica de fora.
        if kind.is_symlink() {
            out.skipped.push(rel);
        } else if kind.is_dir() {
            if !matches!(name.as_str(), "node_modules" | ".git") && !entry.path().join("SKILL.md").exists() {
                collect(root, &format!("{rel}/"), out, total)?;
            }
        } else if rel != "SKILL.md" {
            let size = entry.metadata()?.len();
            let fits =
                out.files.len() < MAX_FILES && size <= MAX_FILE_BYTES && *total + size <= MAX_TOTAL_BYTES;
            if format::is_text_file(&rel) && fits {
                *total += size;
                let text = disk::read_text(&entry.path())?;
                out.files.push(FileRef { path: rel, text: Some(text), size, ..Default::default() });
            } else {
                out.skipped.push(rel);
            }
        }
    }
    Ok(())
}

/// Uma pasta com SKILL.md (os arquivos de apoio vêm junto, dentro dos limites).
pub fn from_dir(dir: &Path, source: Source) -> Result<Candidate> {
    let file = dir.join("SKILL.md");
    if !file.is_file() {
        bail!("Essa pasta não tem um SKILL.md.");
    }
    let text = disk::read_text(&file)?;
    let parsed = format::parse(&text);
    let mut out = Candidate {
        name: format::skill_name(parsed.get("name"), &disk::file_name(dir)),
        description: format::clip(parsed.get("description"), 600),
        text,
        source,
        ..Default::default()
    };
    collect(dir, "", &mut out, &mut 0)?;
    out.has_scripts = out.files.iter().any(|f| format::is_script(&f.path));
    Ok(out)
}

/// Um caminho escolhido pela pessoa: SKILL.md, outro .md (skill num arquivo só) ou pasta com uma ou várias.
pub fn from_path(path: &Path) -> Result<Vec<Candidate>> {
    let file_source = source("file", "Criadas por você");
    if fs::metadata(path)?.is_file() {
        let name = disk::file_name(path);
        if let (true, Some(dir)) = (name == "SKILL.md", path.parent()) {
            return Ok(vec![from_dir(dir, file_source)?]);
        }
        let lower = name.to_lowercase();
        if ![".md", ".markdown", ".txt"].iter().any(|e| lower.ends_with(e)) {
            bail!("Escolha um SKILL.md, um .md ou uma pasta.");
        }
        return Ok(vec![from_text(&disk::read_text(path)?, "file")?]);
    }
    let found = native::find_skills(path, 5);
    if found.is_empty() {
        bail!("Nenhuma SKILL.md nessa pasta.");
    }
    found.iter().take(200).map(|dir| from_dir(dir, file_source.clone())).collect()
}
