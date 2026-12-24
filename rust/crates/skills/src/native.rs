//! As skills que cada IA já tem neste computador. Só leitura: o VeSTA nunca grava em `~/.claude`, `~/.codex` ou na
//! pasta `.claude` de um projeto.

use std::{
    collections::HashSet,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

use vesta_contract::{
    ai::Provider,
    skills::{FoundSkill, NativeSkill},
};

use crate::{disk, format, library::Library};

const SKIP: [&str; 5] = ["node_modules", ".git", "dist", "build", "__pycache__"];
const HEAD_BYTES: u64 = 8192;
const MAX_RESULTS: usize = 5;
const WITH_TEXT: usize = 3;
const MAX_TEXT: usize = 40_000;
const MAX_FILES: usize = 60;

/// Onde as IAs guardam as skills delas (os testes passam pastas temporárias).
#[derive(Clone)]
pub struct Homes {
    pub claude: PathBuf,
    pub codex: PathBuf,
}

/// As pastas com SKILL.md abaixo de `dir`, até `depth` níveis. Instaladores costumam ligar a pasta por um link.
pub fn find_skills(dir: &Path, depth: u32) -> Vec<PathBuf> {
    fn go(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        if dir.join("SKILL.md").is_file() {
            return out.push(dir.to_owned());
        }
        if depth == 0 {
            return;
        }
        let mut entries: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name();
            if path.is_dir() && !name.to_str().is_some_and(|n| SKIP.contains(&n)) {
                go(&path, depth - 1, out);
            }
        }
    }
    let mut out = Vec::new();
    go(dir, depth, &mut out);
    out
}

pub fn head(file: &Path, bytes: u64) -> String {
    let mut buf = Vec::new();
    if let Ok(file) = File::open(file) {
        let _ = file.take(bytes).read_to_end(&mut buf);
    }
    String::from_utf8_lossy(&buf).into_owned()
}

/// `<cache>/<mercado>/<plugin>/<versão>`: só a versão mais nova de cada plugin conta.
fn plugin_roots(cache: &Path) -> Vec<(PathBuf, String)> {
    let modified = |p: &PathBuf| fs::metadata(p).and_then(|m| m.modified()).ok();
    disk::subdirs(cache)
        .iter()
        .flat_map(|market| disk::subdirs(market))
        .filter_map(|plugin| {
            let newest = disk::subdirs(&plugin).into_iter().max_by_key(modified)?;
            Some((newest, format!("plugin {}", disk::file_name(&plugin))))
        })
        .collect()
}

fn items(provider: Provider, roots: Vec<(PathBuf, String)>) -> Vec<NativeSkill> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (root, label) in roots {
        for dir in find_skills(&root, 4) {
            let parsed = format::parse(&head(&dir.join("SKILL.md"), HEAD_BYTES));
            let name = format::skill_name(parsed.get("name"), &disk::file_name(&dir));
            // A mesma skill alcançada duas vezes (cópia sincronizada, duas raízes) aparece uma vez.
            if !name.is_empty() && seen.insert(format!("{name}|{label}")) {
                out.push(NativeSkill {
                    provider,
                    name,
                    description: format::clip(parsed.get("description"), 400),
                    label: label.clone(),
                    dir: dir.to_string_lossy().into_owned(),
                    in_vesta: false,
                });
            }
        }
    }
    out
}

/// `projects`: (nome, pasta) dos projetos ligados ao VeSTA.
pub fn scan(homes: &Homes, projects: &[(String, PathBuf)]) -> Vec<NativeSkill> {
    let mut claude = vec![(homes.claude.join("skills"), "~/.claude/skills".to_owned())];
    claude.extend(plugin_roots(&homes.claude.join("plugins/cache")));
    claude
        .extend(projects.iter().map(|(name, path)| (path.join(".claude/skills"), format!("projeto {name}"))));
    let mut codex = vec![(homes.codex.join("skills"), "~/.codex/skills".to_owned())];
    codex.extend(plugin_roots(&homes.codex.join("plugins/cache")));
    let mut out = items(Provider::Claude, claude);
    out.extend(items(Provider::Codex, codex));
    out
}

/// 3: mesmo nome; 2: um contém o outro; 1: a descrição cita; 0: nada.
fn score(query: &str, name: &str, description: &str) -> u8 {
    let (q, n) = (format::slug(query), format::slug(name));
    if q.is_empty() {
        0
    } else if q == n {
        3
    } else if n.contains(&q) || (q.len() >= 4 && q.contains(&n)) {
        2
    } else {
        u8::from(description.to_lowercase().contains(query.to_lowercase().trim()))
    }
}

fn files_of(dir: &Path) -> Vec<String> {
    fn go(dir: &Path, prefix: &str, depth: u32, out: &mut Vec<String>) {
        let mut entries: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            if out.len() >= MAX_FILES {
                return;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = format!("{prefix}{name}");
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if depth > 0 && !SKIP.contains(&name.as_str()) {
                    go(&entry.path(), &format!("{rel}/"), depth - 1, out);
                }
            } else if rel != "SKILL.md" {
                out.push(rel);
            }
        }
    }
    let mut out = Vec::new();
    go(dir, "", 3, &mut out);
    out
}

/// Acha uma skill pelo nome na biblioteca e nas IAs instaladas, a melhor primeiro.
pub fn find(query: &str, ai: &str, library: &Library, native: &[NativeSkill]) -> Vec<FoundSkill> {
    let want = match ai.to_lowercase().as_str() {
        "biblioteca" => "vesta".to_owned(),
        "chatgpt" | "openai" => "codex".to_owned(),
        "claude code" | "claude-code" => "claude".to_owned(),
        other => other.to_owned(),
    };
    let wanted = |id: &str| want.is_empty() || want == id;
    let mut hits: Vec<(u8, FoundSkill)> = Vec::new();
    for s in library.list().into_iter().filter(|_| wanted("vesta")) {
        let found = FoundSkill {
            origem: "Biblioteca do VeSTA".into(),
            ai: "vesta".into(),
            name: s.name.clone(),
            description: s.description.clone(),
            ..Default::default()
        };
        hits.push((score(query, &s.name, &s.description), found));
    }
    for s in native.iter().filter(|s| wanted(s.provider.id())) {
        let who = if s.provider == Provider::Claude { "Claude Code" } else { "Codex" };
        let found = FoundSkill {
            origem: format!("{who} · {}", s.label),
            ai: s.provider.id().into(),
            name: s.name.clone(),
            description: s.description.clone(),
            path: Some(s.dir.clone()),
            ..Default::default()
        };
        hits.push((score(query, &s.name, &s.description), found));
    }
    hits.retain(|h| h.0 > 0);
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    let mut out: Vec<FoundSkill> = hits.into_iter().take(MAX_RESULTS).map(|h| h.1).collect();
    for (i, hit) in out.iter_mut().enumerate() {
        let text = |file: PathBuf| (i < WITH_TEXT).then(|| format::clip(&head(&file, 400_000), MAX_TEXT));
        if let Some(path) = &hit.path {
            hit.text = text(Path::new(path).join("SKILL.md")).filter(|t| !t.is_empty());
            hit.files = files_of(Path::new(path));
        } else if i < WITH_TEXT
            && let Ok(skill) = library.read(&hit.name)
        {
            hit.text = Some(format::clip(&skill.text, MAX_TEXT));
            hit.files = skill.files.into_iter().map(|f| f.path).collect();
        }
    }
    out
}
