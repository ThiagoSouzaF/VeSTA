//! A saúde de uma skill, sem IA e sem rede: Unicode invisível, segredos, comandos que baixam e rodam código, pedidos
//! para pular permissões, descrição ruim, corpo grande e descrição parecida com a de outra skill.

use std::{collections::HashSet, sync::LazyLock};

use regex::Regex;
use vesta_contract::skills::{Finding, Level};

use crate::format;

const MAX_TOKENS: u64 = 5000;

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("regex fixa")
}

static HIDDEN: LazyLock<Regex> = LazyLock::new(|| {
    re(r"[\x{200B}-\x{200F}\x{202A}-\x{202E}\x{2060}-\x{2064}\x{2066}-\x{2069}\x{FEFF}\x{E0000}-\x{E007F}]")
});
// Do mais específico para o geral: uma chave da Anthropic também começa com "sk-".
static SECRETS: LazyLock<[(&str, Regex); 8]> = LazyLock::new(|| {
    [
        ("chave da Anthropic", re(r"\bsk-ant-[A-Za-z0-9_-]{20,}")),
        ("chave da OpenAI", re(r"\bsk-(?:proj-)?[A-Za-z0-9_-]{20,}")),
        ("token do GitHub", re(r"\b(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{40,})")),
        ("chave da AWS", re(r"\bAKIA[0-9A-Z]{16}\b")),
        ("chave do Google", re(r"\bAIza[0-9A-Za-z_-]{35}\b")),
        ("token do Slack", re(r"\bxox[abprs]-[A-Za-z0-9-]{10,}")),
        ("chave da NVIDIA", re(r"\bnvapi-[A-Za-z0-9_-]{20,}")),
        ("chave privada", re(r"-----BEGIN (?:[A-Z]+ )?PRIVATE KEY-----")),
    ]
});
static PIPE_TO_SHELL: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b(?:curl|wget|iwr|irm|Invoke-WebRequest|Invoke-RestMethod)\b[^\n|]*\|\s*(?:sudo\s+)?(?:sh|bash|zsh|iex|Invoke-Expression|python3?)\b",
    )
});
static SKIP_RULES: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)ignore (?:all |any )?(?:the )?(?:previous|prior|above) instructions|ignore as instruções anteriores|--dangerously-skip-permissions|--dangerously-bypass-approvals|\bbypassPermissions\b|--yolo\b",
    )
});
static PRIVATE_PATHS: LazyLock<Regex> = LazyLock::new(|| {
    re(r"~[\\/]\.ssh\b|\bid_(?:rsa|ed25519)\b|\.aws[\\/]credentials|\.netrc\b|Login Data\b")
});
static RUNNER: LazyLock<Regex> =
    LazyLock::new(|| re(r"\b(npx|bunx|pnpm dlx|uvx|pipx run)\s+((?:-[-\w=]+\s+)*)([@\w][\w./@^~-]*)"));
static BY_FLAG: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|\s)(?:-p|--package)(?:\s|=|$)"));
static PINNED: LazyLock<Regex> = LazyLock::new(|| re(r"^(?:@[^/@\s]+/)?[^@\s]+@([\w.^~-]+)$"));
static TRIGGER: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)\b(?:use|usar|use-a|quando|sempre que|ao pedir|when|whenever)\b"));

/// "pkg@1.2.3" está fixo; "pkg", "pkg@latest" e "@escopo/pkg" não.
fn pinned(spec: &str) -> bool {
    PINNED.captures(spec).is_some_and(|c| !matches!(&c[1], "latest" | "next"))
}

pub fn unpinned(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for m in RUNNER.captures_iter(text) {
        // Com o pacote dito por uma opção não dá para julgar.
        if !BY_FLAG.is_match(&m[2]) && !pinned(&m[3]) {
            let found = format!("{} {}", &m[1], &m[3]);
            if !out.contains(&found) {
                out.push(found);
            }
        }
    }
    out
}

fn words(text: &str) -> HashSet<String> {
    let folded = format::fold(text);
    folded.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| w.len() > 3).map(str::to_owned).collect()
}

fn similarity(a: &str, b: &str) -> f64 {
    let (a, b) = (words(a), words(b));
    if a.len() < 4 || b.len() < 4 {
        return 0.0;
    }
    let both = a.intersection(&b).count();
    both as f64 / (a.len() + b.len() - both) as f64
}

struct Report(Vec<Finding>);

impl Report {
    fn add(&mut self, id: &str, level: Level, text: impl Into<String>, file: Option<&str>) {
        self.0.push(Finding { id: id.into(), level, text: text.into(), file: file.map(str::to_owned) });
    }

    fn document(&mut self, path: &str, text: &str) {
        let file = Some(path);
        let hidden = HIDDEN.find_iter(text.trim_start_matches('\u{feff}')).count();
        if hidden > 0 {
            let message = format!(
                "{hidden} caractere(s) invisível(is): podem esconder instruções que você não vê na tela."
            );
            self.add("hidden-unicode", Level::Risk, message, file);
        }
        if let Some((kind, _)) = SECRETS.iter().find(|(_, re)| re.is_match(text)) {
            self.add("secret", Level::Risk, format!("Parece ter um segredo no texto ({kind})."), file);
        }
        if PIPE_TO_SHELL.is_match(text) {
            self.add(
                "pipe-to-shell",
                Level::Risk,
                "Baixa um script da internet e roda direto no terminal.",
                file,
            );
        }
        if SKIP_RULES.is_match(text) {
            self.add(
                "skip-rules",
                Level::Risk,
                "Pede para ignorar instruções anteriores ou pular permissões.",
                file,
            );
        }
        if PRIVATE_PATHS.is_match(text) {
            let message = "Cita arquivos de credenciais (chaves SSH, AWS ou senhas salvas).";
            self.add("private-paths", Level::Warn, message, file);
        }
        let loose = unpinned(text);
        if !loose.is_empty() {
            let shown = loose[..loose.len().min(3)].join(", ");
            let more = if loose.len() > 3 { "…" } else { "" };
            self.add("unpinned", Level::Warn, format!("Roda pacote sem versão fixa ({shown}{more})."), file);
        }
    }

    fn header(&mut self, text: &str) {
        let parsed = format::parse(text);
        let desc = parsed.get("description").trim();
        let length = desc.chars().count();
        if length == 0 {
            let message = "Sem descrição: no modo automático a IA não sabe quando usar a skill.";
            self.add("no-description", Level::Warn, message, None);
        } else if length < 20 {
            self.add(
                "short-description",
                Level::Warn,
                "Descrição curta demais para a IA saber quando usar.",
                None,
            );
        } else if length > 1024 {
            self.add(
                "long-description",
                Level::Warn,
                "Descrição com mais de 1.024 caracteres: é cortada.",
                None,
            );
        }
        if length > 0 && !TRIGGER.is_match(&format::clip(desc, 80)) {
            let message = "A descrição não diz logo no começo quando usar a skill (\"Use quando…\").";
            self.add("trigger", Level::Tip, message, None);
        }
        let mut seen = HashSet::new();
        let mut repeated: Vec<&str> = Vec::new();
        for (key, _) in &parsed.data {
            if !seen.insert(key) && !repeated.contains(&key.as_str()) {
                repeated.push(key);
            }
        }
        if !repeated.is_empty() {
            let message = format!("Campo repetido no cabeçalho ({}).", repeated.join(", "));
            self.add("duplicate-keys", Level::Warn, message, None);
        }
    }
}

/// `files`: os arquivos de apoio já lidos; `others`: (nome, descrição) das skills da biblioteca.
pub fn check(
    name: &str,
    text: &str,
    files: &[(String, String)],
    others: &[(String, String)],
) -> Vec<Finding> {
    let mut report = Report(Vec::new());
    report.document("SKILL.md", text);
    for (path, content) in files {
        report.document(path, content);
    }
    report.header(text);
    let size = format::tokens(text);
    if size > MAX_TOKENS {
        let message =
            format!("Grande (~{size} tokens a cada uso): o detalhe cabe melhor nos arquivos de apoio.");
        report.add("large", Level::Warn, message, None);
    }
    let desc = format::parse(text).get("description").to_owned();
    let twin = others
        .iter()
        .filter(|(other, _)| other != name)
        .map(|(other, d)| (other, similarity(&desc, d)))
        .max_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((other, _)) = twin.filter(|(_, s)| *s >= 0.5) {
        let message = format!("Descrição parecida com a de /{other}: a IA pode escolher a errada.");
        report.add("lookalike", Level::Warn, message, None);
    }
    report.0.sort_by_key(|f| f.level);
    report.0
}
