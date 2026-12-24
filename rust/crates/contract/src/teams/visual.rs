//! O visual salvo de uma equipe e a conferência de uma cena. Uma cena é um HTML autocontido que desenha a mesa; aqui
//! não se gera nem se desenha nada.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::Extra;

const MAX_BYTES: usize = 3 * 512 * 1024;

pub struct ScenePreset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}

pub const SCENE_PRESETS: [ScenePreset; 4] = [
    ScenePreset {
        id: "manga",
        name: "Mangá",
        description: "Redação em nanquim e retícula, traço de mangá e balões.",
    },
    ScenePreset {
        id: "pixel",
        name: "Pixel art",
        description: "Escritório 16 bits com sprites animados quadro a quadro.",
    },
    ScenePreset {
        id: "aquarela",
        name: "Aquarela",
        description: "Ateliê em aquarela, papel com textura e luz da tarde.",
    },
    ScenePreset {
        id: "cyberpunk",
        name: "Cyberpunk",
        description: "Sala de comando com neon, chuva e hologramas.",
    },
];

pub fn scene_preset(id: &str) -> Option<&'static ScenePreset> {
    SCENE_PRESETS.iter().find(|p| p.id == id)
}

/// Uma cena (`version` 3, `kind` "scene"). A arte das versões antigas fica inteira em `extra`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TeamVisual {
    pub version: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// Vazio numa cena própria da equipe.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub prompt: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub provider: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    pub created_at: i64,
    /// Muda a cada arquivo novo, para a tela não mostrar um antigo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rev: Option<u32>,
    pub enabled: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for TeamVisual {
    fn default() -> Self {
        Self {
            version: 3,
            kind: "scene".into(),
            preset: None,
            name: String::new(),
            prompt: String::new(),
            provider: String::new(),
            model: String::new(),
            created_at: 0,
            rev: None,
            enabled: true,
            extra: Extra::new(),
        }
    }
}

fn rule(pattern: &str) -> Regex {
    Regex::new(pattern).expect("padrão fixo e testado")
}

static BASE: LazyLock<Regex> = LazyLock::new(|| rule(r"(?i)<base(?:\s+[a-z][\w-]*\s*(?:=|/?>|\s)|\s*/?>)"));
static REFRESH: LazyLock<Regex> =
    LazyLock::new(|| rule(r#"(?i)<meta\s[^>]*http-equiv\s*=\s*["']?\s*refresh"#));
static ADDRESSES: LazyLock<[Regex; 5]> = LazyLock::new(|| {
    [
        rule(r#"(?i)\b(?:src|href|action|poster|xlink:href)\s*=\s*["']?([^"'\s>]*)"#),
        rule(r#"(?i)url\(\s*["']?([^"')]*)"#),
        rule(r#"(?i)@import\s+(?:url\(\s*)?["']?([^"');\s]*)"#),
        rule(r#"\bimport\s*(?:\(\s*)?["']([^"']*)["']"#),
        rule(r#"\bfrom\s+["']([^"']*)["']"#),
    ]
});
static NETWORK: LazyLock<Regex> = LazyLock::new(|| rule(r"(?i)^\s*(?:https?:)?//"));

/// O que impede uma cena de ser guardada (a política de conteúdo já bloqueia a rede; isto explica o motivo).
pub fn scene_problems(html: &str) -> Vec<String> {
    if html.trim().is_empty() {
        return vec!["a cena está vazia".into()];
    }
    let mut problems = Vec::new();
    if html.len() > MAX_BYTES {
        problems.push("a cena passa de 1,5 MB".into());
    }
    if BASE.is_match(html) {
        problems.push("a cena não pode ter <base>".into());
    }
    if REFRESH.is_match(html) {
        problems.push("a cena não pode ter meta refresh".into());
    }
    let remote: Vec<&str> = ADDRESSES
        .iter()
        .flat_map(|r| r.captures_iter(html))
        .filter_map(|c| c.get(1).map(|m| m.as_str()))
        .filter(|address| NETWORK.is_match(address))
        .take(2)
        .collect();
    if !remote.is_empty() {
        let found = remote.join(", ");
        problems.push(format!(
            "a cena não pode carregar nada da rede ({found}): desenhe tudo no próprio arquivo"
        ));
    }
    problems
}
