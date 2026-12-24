//! Transforma as respostas do AI Memory em texto que a IA e a pessoa leem, e acha falhas escondidas nelas.

use std::collections::HashSet;

use serde_json::Value;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// No máximo `max` caracteres, marcando o corte.
pub fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        None => text.to_owned(),
        Some(_) => text.chars().take(max.saturating_sub(1)).chain(['…']).collect(),
    }
}

pub fn head(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Nomes de arquivo que funcionam em qualquer lugar: ASCII, minúsculas e hífens.
pub fn slug(text: &str, max: usize, fallback: &str) -> String {
    let plain: String = text.nfd().filter(|c| !is_combining_mark(*c)).collect::<String>().to_lowercase();
    let words: Vec<&str> =
        plain.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let slug = head(&words.join("-"), max);
    if slug.is_empty() { fallback.to_owned() } else { slug }
}

/// Falhas que vêm dentro de um JSON em vez de `isError`.
pub fn payload_error(text: &str) -> Option<String> {
    let value: Value = serde_json::from_str(text.trim()).ok()?;
    let error = &value["error"];
    if !(error.is_null() || error == false || error == "") {
        let message = error.as_str().or_else(|| error["message"].as_str());
        return Some(message.map_or_else(|| error.to_string(), str::to_owned));
    }
    if value["ok"] == false || value["success"] == false {
        let message = value["message"].as_str().or_else(|| value["reason"].as_str());
        return Some(message.unwrap_or("Falha no AI Memory").to_owned());
    }
    (value["reason"] == "precondition_failed")
        .then(|| "A página mudou antes da gravação (precondition_failed)".to_owned())
}

fn str_of<'a>(value: &'a Value, keys: &[&str]) -> &'a str {
    keys.iter().find_map(|k| value[k].as_str().filter(|s| !s.is_empty())).unwrap_or_default()
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// O JSON de `memory_briefing` em poucas linhas.
pub fn briefing(raw: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(raw) else { return head(raw, 3000) };
    let count = |v: &Value| v.as_u64().unwrap_or(0);
    let week = match &value["activity_7d"] {
        Value::Null => String::new(),
        activity => format!(" ({} nos últimos 7 dias)", count(&activity["sessions"])),
    };
    let mut lines = vec![format!(
        "Projeto {}: {} páginas, {} sessões{week}.",
        str_of(&value["scope"], &["project"]),
        count(&value["counts"]["pages_latest"]),
        count(&value["counts"]["sessions"]),
    )];
    let handoffs = count(&value["pending_handoff_count"]);
    if handoffs > 0 {
        lines.push(format!("{handoffs} passagem(ns) de contexto pendente(s) de outra IA."));
    }
    for rule in items(&value["rules"]) {
        let path = str_of(rule, &["path"]);
        let place = if path.is_empty() { String::new() } else { format!(" ({path})") };
        lines.push(format!("Regra: {}{place}", str_of(rule, &["title", "path"])));
    }
    for slot in items(&value["slots"]) {
        let name = str_of(slot, &["title", "path"]);
        let name = if name.is_empty() { slot.to_string() } else { name.to_owned() };
        lines.push(head(&format!("Decisão: {name}"), 200));
    }
    let recent: Vec<String> = items(&value["recent_pages"])
        .iter()
        .take(8)
        .map(|p| format!("{} ({})", str_of(p, &["title", "path"]), str_of(p, &["path"])))
        .collect();
    if !recent.is_empty() {
        lines.push(format!("Páginas recentes: {}", recent.join("; ")));
    }
    head(&lines.join("\n"), 3000)
}

/// Tira marcação de destaque e o título repetido de um trecho.
fn unmark(text: &str) -> String {
    let text = text.replace("<mark>", "").replace("</mark>", "");
    let mut skipped = false;
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| {
            let heading = !skipped && line.starts_with('#') && line.trim_start_matches('#').starts_with(' ');
            skipped |= heading;
            !heading
        })
        .collect();
    one_line(&kept.join("\n"))
}

/// O JSON de `memory_query` em linhas, só com o que o projeto ainda não recebeu. O perfil vai à parte.
pub fn hits(raw: &str, exclude: &[String], picked: &mut Vec<String>) -> String {
    let Ok(value) = serde_json::from_str::<Value>(raw) else { return head(raw.trim(), 2000) };
    let skip: HashSet<&str> = exclude.iter().map(String::as_str).collect();
    let mut lines = Vec::new();
    for hit in items(&value["hits"]).iter().filter(|h| !skip.contains(str_of(h, &["path"]))).take(4) {
        let path = str_of(hit, &["path"]);
        let body = head(&unmark(str_of(hit, &["snippet"])), 220);
        let mut line = format!("- {}", unmark(str_of(hit, &["title", "path"])));
        if !path.is_empty() {
            picked.push(path.to_owned());
            line += &format!(" ({path})");
        }
        if !body.is_empty() {
            line += &format!(": {body}");
        }
        lines.push(line);
    }
    if lines.is_empty() {
        return String::new();
    }
    format!("Notas do projeto que parecem relacionadas:\n{}", lines.join("\n"))
}

const PROFILE_ORDER: [&str; 7] = ["workflow", "style", "testing", "tools", "habits", "stack", "architecture"];

/// Uma linha por preferência `(categoria, texto)`, as mais importantes primeiro, até `max` caracteres. A citação que
/// o servidor acrescenta (` - "..."`) fica de fora.
pub fn profile(mut entries: Vec<(String, String)>, max: usize) -> String {
    entries.sort_by_key(|(c, _)| PROFILE_ORDER.iter().position(|p| p == c).unwrap_or(PROFILE_ORDER.len()));
    let mut out = String::new();
    let mut size = 0;
    for (category, statement) in entries {
        let quote = statement
            .match_indices(" - ")
            .find(|(at, _)| statement[at + 3..].trim_start().starts_with(['"', '“']));
        let mut text = one_line(quote.map_or(statement.as_str(), |(at, _)| &statement[..at]));
        if text.is_empty() {
            continue;
        }
        if text.chars().count() > 240 {
            text = head(&text, 237) + "...";
        }
        let line = format!("- [{category}] {text}");
        size += line.chars().count() + 1;
        if size > max {
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out += &line;
    }
    out
}

/// Palavras comuns demais para buscar (casariam com quase toda página).
const STOP_WORDS: &str = "que com para por uma uns umas dos das nos nas num numa pelo pela pelos pelas sem sob sobre \
    entre ate até mas mais menos muito muita muitos como quando onde qual quais quem isso isto esse essa esses essas \
    este esta estes estas aquele aquela aqui ali ser sao são foi era tem ter tinha vai vou pode posso fazer faz faça \
    faca agora ainda tambem também ja já nao não sim seu sua seus suas meu minha meus minhas voce você voces vocês \
    ele ela eles elas nós nos the and for with that this from have are was you your not but can will what please \
    favor quero queria gostaria preciso ajuda ajude deve devem cada todo toda todos todas";

/// A expressão de busca só com as palavras que significam algo; vazia quando não há nenhuma.
pub fn search_expression(query: &str) -> String {
    let stop: HashSet<&str> = STOP_WORDS.split_whitespace().collect();
    let mut terms: Vec<String> = Vec::new();
    for word in query.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-')) {
        let word = word.to_lowercase();
        if word.chars().count() >= 3 && !stop.contains(word.as_str()) && !terms.contains(&word) {
            terms.push(word);
        }
    }
    terms.iter().take(12).map(|t| format!("\"{t}\"")).collect::<Vec<_>>().join(" OR ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_hidden_in_payloads_are_found() {
        assert!(payload_error(r#"{"error":"página recusada"}"#).unwrap().contains("recusada"));
        assert_eq!(payload_error(r#"{"ok":false,"message":"não gravou"}"#).unwrap(), "não gravou");
        assert!(payload_error(r#"{"reason":"precondition_failed"}"#).unwrap().contains("mudou"));
        assert_eq!(payload_error(r#"{"page_id":"x","path":"a.md"}"#), None);
        assert_eq!(payload_error("texto livre"), None);
    }

    #[test]
    fn what_reaches_the_ai_is_compact_and_new() {
        assert_eq!(briefing("texto"), "texto");
        let raw = r#"{"counts":{"pages_latest":2,"sessions":1},"scope":{"project":"x"},
            "rules":[{"title":"R","path":"_rules/r.md"}]}"#;
        assert!(briefing(raw).contains("Projeto x: 2 páginas") && briefing(raw).contains("Regra: R"));

        let raw = r##"{"hits":[{"path":"a.md","title":"A","snippet":"# A\n<mark>TTL</mark> em ms"},
            {"path":"b.md","title":"B"}]}"##;
        let mut picked = Vec::new();
        let text = hits(raw, &["b.md".into()], &mut picked);
        assert!(text.ends_with("- A (a.md): TTL em ms"), "{text}");
        assert_eq!(picked, ["a.md"]);
        assert_eq!(hits(raw, &["a.md".into(), "b.md".into()], &mut picked), "");

        let entries = vec![
            ("stack".into(), "Rust".into()),
            ("workflow".into(), "Teste antes - \"citação\" (vesta/inbox)".into()),
        ];
        assert_eq!(profile(entries, 3000), "- [workflow] Teste antes\n- [stack] Rust");
        assert_eq!(
            search_expression("como faço para o login expirar?"),
            "\"faço\" OR \"login\" OR \"expirar\""
        );
        assert_eq!(slug("Ação: TTL em ms!", 60, "x"), "acao-ttl-em-ms");
    }
}
