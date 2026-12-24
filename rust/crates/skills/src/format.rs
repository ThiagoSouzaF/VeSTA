//! O formato SKILL.md (o mesmo do Claude Code e do Codex): um cabeçalho com `chave: valor` e o corpo em Markdown.

use std::sync::LazyLock;

use regex::Regex;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// Limites de uma skill: bastam para as maiores de verdade, não para um repositório inteiro.
pub const MAX_FILES: usize = 60;
pub const MAX_FILE_BYTES: u64 = 200_000;
pub const MAX_TOTAL_BYTES: u64 = 1_500_000;

static FRONT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)^---\n(.*?)\n---[ \t]*(?:\n|$)").expect("regex fixa"));
static FIELD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([A-Za-z][\w-]*):\s*(.*)$").expect("regex fixa"));
static TEXT_EXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\.(md|markdown|txt|json|ya?ml|toml|csv|tsv|js|cjs|mjs|ts|tsx|jsx|py|sh|ps1|bat|cmd|rb|go|rs|java|kt|sql|html|css|xml|ini|cfg|env\.example|tla|mmd|dot)$|(^|/)(LICENSE|README|NOTICE)$")
        .expect("regex fixa")
});
static SCRIPT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\.(js|cjs|mjs|ts|tsx|py|sh|ps1|bat|cmd|rb|go|rs|java|kt|exe)$|(^|/)scripts/")
        .expect("regex fixa")
});

/// Tokens aproximados (cerca de 3,6 caracteres cada).
pub fn tokens(text: &str) -> u64 {
    (text.chars().count() as f64 / 3.6).ceil() as u64
}

pub fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

pub fn is_name(name: &str) -> bool {
    name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

pub fn fold(text: &str) -> String {
    text.to_lowercase().nfd().filter(|c| !is_combining_mark(*c)).collect()
}

/// Sem acentos, minúsculas e "-" no lugar do resto.
pub fn slug(text: &str) -> String {
    let folded = fold(text);
    let parts = folded.split(|c: char| !c.is_ascii_alphanumeric()).filter(|p| !p.is_empty());
    clip(&parts.collect::<Vec<_>>().join("-"), 64)
}

/// O nome (e o que vem depois da "/"): o do cabeçalho, senão o reserva. Vazio se nada servir.
pub fn skill_name(declared: &str, fallback: &str) -> String {
    slug(if declared.is_empty() { fallback } else { declared })
}

#[derive(Default)]
pub struct Parsed {
    /// Os campos do cabeçalho, na ordem do arquivo.
    pub data: Vec<(String, String)>,
    pub body: String,
}

impl Parsed {
    pub fn get(&self, key: &str) -> &str {
        self.data.iter().rev().find(|(k, _)| k == key).map_or("", |(_, v)| v)
    }
}

fn unquote(value: &str) -> String {
    let t = value.trim();
    let quoted = |q: char| t.len() >= 2 && t.starts_with(q) && t.ends_with(q);
    if quoted('"') {
        t[1..t.len() - 1].replace("\\\"", "\"").replace("\\\\", "\\")
    } else if quoted('\'') {
        t[1..t.len() - 1].replace("''", "'")
    } else {
        t.to_owned()
    }
}

/// Lê só o que as skills usam: `chave: valor`, valores entre aspas e blocos `>` e `|`.
pub fn parse(text: &str) -> Parsed {
    let src = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let Some(front) = FRONT.captures(&src) else {
        return Parsed { data: Vec::new(), body: src.trim().to_owned() };
    };
    let mut data = Vec::new();
    let mut lines = front[1].split('\n').peekable();
    while let Some(line) = lines.next() {
        let Some(field) = FIELD.captures(line) else { continue };
        let raw = field[2].trim();
        let value = if matches!(raw, ">" | "|" | ">-" | ">+" | "|-" | "|+") {
            let mut block = Vec::new();
            while let Some(next) =
                lines.next_if(|l| l.trim().is_empty() || l.starts_with(char::is_whitespace))
            {
                block.push(next.trim());
            }
            if raw.starts_with('>') {
                block.join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
            } else {
                block.join("\n").trim().to_owned()
            }
        } else {
            unquote(&field[2])
        };
        data.push((field[1].to_owned(), value));
    }
    Parsed { data, body: src[front[0].len()..].trim().to_owned() }
}

/// Reescreve o cabeçalho com `key: value`, mantendo os outros campos e o corpo.
pub fn with_field(text: &str, key: &str, value: &str) -> String {
    let Parsed { mut data, body } = parse(text);
    match data.iter_mut().find(|(k, _)| k == key) {
        Some(field) => field.1 = value.to_owned(),
        None => data.push((key.to_owned(), value.to_owned())),
    }
    let yaml: Vec<String> = data
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| format!("{k}: {}", serde_json::Value::from(v.as_str())))
        .collect();
    format!("---\n{}\n---\n\n{body}\n", yaml.join("\n"))
}

/// Arquivos que acompanham uma skill e dá para ler como texto.
pub fn is_text_file(path: &str) -> bool {
    TEXT_EXT.is_match(path) || !path.rsplit('/').next().unwrap_or(path).contains('.')
}

pub fn is_script(path: &str) -> bool {
    SCRIPT.is_match(path)
}
