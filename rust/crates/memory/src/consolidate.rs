//! O que a IA lê e escreve ao consolidar a memória (só regras, sem efeitos).
//!
//! Um lote = um projeto: os trechos de conversa esperando e as memórias que vieram de conversas. A IA devolve as
//! páginas a escrever (novas, atualizadas ou uma que junta várias repetidas) e as que ficaram sobrando. O que a pessoa
//! escreveu (notas e preferências) nunca vai, então nunca é juntado nem apagado.

use std::collections::{BTreeMap, HashSet};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use vesta_contract::{
    ai::Provider,
    chat::{Message, Role, TurnStatus},
    memory::{Note, NoteKind},
    now,
    redact::redact,
};

use crate::{
    sessions::Session,
    text::{clip, one_line, slug},
};

const STRETCH_CHARS: usize = 25000;
const PAGE_CHARS: usize = 35000;
const MAX_STRETCHES: usize = 12;
const MAX_PAGES: usize = 30;

/// Um trecho de conversa esperando a consolidação.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Waiting {
    pub session_id: String,
    pub chat_id: String,
    pub project_id: Option<String>,
    pub provider: Provider,
    pub started_at: i64,
    pub ended_at: i64,
    pub turns: u32,
    pub attempts: u32,
}

impl Waiting {
    pub fn of(session: &Session, chat: &str) -> Self {
        Self {
            session_id: session.id.clone(),
            chat_id: chat.into(),
            project_id: session.project_id.clone(),
            provider: session.provider,
            started_at: session.started_at,
            ended_at: now(),
            turns: session.turns,
            attempts: 0,
        }
    }
}

#[derive(Debug)]
pub struct Stretch {
    pub item: Waiting,
    pub title: String,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct Batch {
    pub project: Option<String>,
    pub stretches: Vec<Stretch>,
    pub pages: Vec<Note>,
}

fn from_conversations(note: &Note) -> bool {
    matches!(note.kind, NoteKind::Insight | NoteKind::Session)
}

/// As mensagens de um trecho, como linhas simples.
pub fn stretch_text<'a>(messages: impl IntoIterator<Item = &'a Message>, item: &Waiting) -> String {
    let span = item.started_at - 5000..=item.ended_at + 5000;
    let lines: Vec<String> = messages
        .into_iter()
        .filter(|m| !m.text.is_empty() && span.contains(&m.created_at))
        .filter(|m| m.role == Role::User || m.status != TurnStatus::Error)
        .map(|m| match m.role {
            Role::User => format!("Pessoa: {}", clip(&redact(&m.text), 2000)),
            Role::Assistant => format!("IA: {}", clip(&redact(&m.text), 3000)),
        })
        .collect();
    lines.join("\n\n")
}

fn excerpt(note: &Note) -> String {
    clip(&one_line(&redact(&note.body)), 600)
}

/// Grupos seguidos que somam até `budget` (e até `max` itens).
fn chunks<T>(list: Vec<T>, size: impl Fn(&T) -> usize, budget: usize, max: usize) -> Vec<Vec<T>> {
    let mut out: Vec<Vec<T>> = Vec::new();
    let mut used = 0;
    for item in list {
        let n = size(&item);
        match out.last_mut() {
            Some(last) if last.len() < max && used + n <= budget => last.push(item),
            _ => {
                out.push(vec![item]);
                used = 0;
            }
        }
        used += n;
    }
    out
}

/// Um projeto por lote. `compact` diz se as memórias de um projeto sem novidade vão também (precisa de duas ou mais);
/// um projeto com trechos sempre as manda, para o material novo se juntar ao que já existe.
pub fn batches(stretches: Vec<Stretch>, memories: Vec<Note>, compact: impl Fn(&str) -> bool) -> Vec<Batch> {
    let mut projects: BTreeMap<String, (Vec<Stretch>, Vec<Note>)> = BTreeMap::new();
    for stretch in stretches {
        projects.entry(stretch.item.project_id.clone().unwrap_or_default()).or_default().0.push(stretch);
    }
    let mut pages: BTreeMap<String, Vec<Note>> = BTreeMap::new();
    for note in memories.into_iter().filter(from_conversations) {
        pages.entry(note.project_id.clone().unwrap_or_default()).or_default().push(note);
    }
    for (key, pages) in pages {
        if projects.contains_key(&key) || (pages.len() >= 2 && compact(&key)) {
            projects.entry(key).or_default().1 = pages;
        }
    }
    let mut out = Vec::new();
    for (key, (stretches, mut pages)) in projects {
        // Páginas do mesmo tipo lado a lado, para as repetidas se encontrarem no mesmo lote.
        pages.sort_by(|a, b| a.path.cmp(&b.path));
        let mut s = chunks(stretches, |x| x.text.len(), STRETCH_CHARS, MAX_STRETCHES).into_iter();
        let mut g = chunks(pages, |n| excerpt(n).len() + 120, PAGE_CHARS, usize::MAX).into_iter();
        loop {
            let (stretches, pages) = (s.next(), g.next());
            if stretches.is_none() && pages.is_none() {
                break;
            }
            out.push(Batch {
                project: (!key.is_empty()).then(|| key.clone()),
                stretches: stretches.unwrap_or_default(),
                pages: pages.unwrap_or_default(),
            });
        }
    }
    out
}

const RULES: &str = r#"## Regras
- Não use ferramentas nem altere arquivos: só leia e responda.
- Guarde só o que é durável: regras do projeto, armadilhas (o que deu errado e por quê), decisões (o que foi escolhido e o motivo) e conceitos (como algo funciona). Ignore conversa passageira.
- Junte memórias repetidas ou parecidas numa página só, curta e completa, e liste em "replaces" o path de todas as que ela substitui. Prefira poucas páginas densas a muitas pequenas.
- Resumos de conversa (sessions/, conversas/) que só repetem o que já está numa página, ou que não têm nada durável, vão em "remove".
- Nunca remova uma informação única: se só uma memória tem um fato, ele precisa continuar em alguma página.
- Para atualizar uma memória, devolva o mesmo "path" com o texto completo novo.
- Cada página: título curto e corpo em markdown que se entende sozinho, sem citar "a conversa".
- Nunca copie senhas, tokens, chaves ou dados pessoais.
- Um resumo de 1 a 3 frases só para conversas novas com contexto útil que não virou página.
- Se não houver nada a mudar, devolva listas vazias.

## Resposta
Só um bloco ```json, neste formato:
```json
{"pages":[{"type":"rule|gotcha|decision|concept","title":"...","body":"...","path":"(opcional, para atualizar)","replaces":["paths que esta página substitui"]}],"remove":["paths"],"sessions":[{"id":"<id da conversa>","title":"...","summary":"..."}]}
```"#;

pub fn prompt(project_name: Option<&str>, batch: &Batch) -> String {
    let place = match project_name {
        Some(name) => format!("do projeto \"{name}\""),
        None => "do espaço pessoal (fora de projetos)".into(),
    };
    let attr = |v: &str| v.replace('"', "'");
    let mut out = format!(
        "Você é o consolidador da memória compartilhada do VeSTA, {place}.\n\
         Seu trabalho é deixar a memória menor, sem repetição e fácil de usar por qualquer IA em conversas futuras.\n\n\
         {RULES}"
    );
    if !batch.pages.is_empty() {
        out += &format!("\n\n## Memórias atuais ({}, resumidas)", batch.pages.len());
        for n in &batch.pages {
            let title = attr(&clip(&n.title, 100));
            out +=
                &format!("\n<memoria path=\"{}\" titulo=\"{title}\">{}</memoria>", attr(&n.path), excerpt(n));
        }
    }
    if !batch.stretches.is_empty() {
        out += "\n\n## Conversas novas";
        for s in &batch.stretches {
            out += &format!(
                "\n<conversa id=\"{}\" titulo=\"{}\" ia=\"{}\">\n{}\n</conversa>",
                s.item.session_id,
                attr(&clip(&s.title, 80)),
                s.item.provider.id(),
                s.text
            );
        }
    }
    out
}

/// Uma página que a consolidação escreve.
#[derive(Debug, PartialEq)]
pub struct Written {
    pub path: String,
    pub title: String,
    pub body: String,
    pub kind: NoteKind,
    pub session_id: Option<String>,
}

#[derive(Debug, Default)]
pub struct Reply {
    pub written: Vec<Written>,
    pub removed: Vec<String>,
}

/// O último bloco ```json válido; sem bloco, a resposta inteira. A cerca só vale no começo da linha, então código
/// dentro do corpo de uma página não corta o JSON.
fn json_of(reply: &str) -> Option<Value> {
    let mut blocks = Vec::new();
    let mut open: Option<Vec<&str>> = None;
    for line in reply.lines() {
        match (&mut open, line.trim()) {
            (None, "```" | "```json") => open = Some(Vec::new()),
            (Some(_), "```") => blocks.extend(open.take().map(|lines| lines.join("\n"))),
            (Some(lines), _) => lines.push(line),
            (None, _) => {}
        }
    }
    let candidates = blocks.iter().rev().map(String::as_str).chain([reply]);
    candidates.filter_map(|text| serde_json::from_str::<Value>(text.trim()).ok()).find(Value::is_object)
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// Falha sem JSON utilizável, ou quando a IA apagaria quase todas as memórias do lote sem escrever nada.
pub fn parse(reply: &str, session_ids: &HashSet<String>, known: &[Note]) -> Result<Reply> {
    let Some(data) = json_of(reply) else { bail!("A IA não devolveu a consolidação em JSON.") };
    let paths: HashSet<&str> = known.iter().map(|n| n.path.as_str()).collect();
    let listed = |v: &Value| -> Vec<String> {
        items(v).iter().filter_map(Value::as_str).filter(|p| paths.contains(p)).map(str::to_owned).collect()
    };
    let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_owned();
    let title = |v: &str| clip(&redact(&one_line(v)), 120);
    let mut written = Vec::new();
    let mut removed = Vec::new();
    for page in items(&data["pages"]) {
        let folder = match page["type"].as_str() {
            Some("rule") => "_rules/",
            Some("gotcha") => "gotchas/",
            Some("decision") => "decisions/",
            Some("concept") => "concepts/",
            _ => continue,
        };
        let (name, body) = (text(&page["title"]), text(&page["body"]));
        if name.is_empty() || body.is_empty() || written.len() >= MAX_PAGES {
            continue;
        }
        let name = title(&name);
        // Só um caminho do lote é reaproveitado; qualquer outro vira uma página nova na pasta do tipo.
        let path = match page["path"].as_str().filter(|p| paths.contains(p)) {
            Some(path) => path.to_owned(),
            None => format!("{folder}{}.md", slug(&name, 60, "pagina")),
        };
        removed.extend(listed(&page["replaces"]));
        let body = clip(&redact(&body), 6000);
        written.push(Written { path, title: name, body, kind: NoteKind::Insight, session_id: None });
    }
    for session in items(&data["sessions"]) {
        let (id, summary) = (text(&session["id"]), text(&session["summary"]));
        if !session_ids.contains(&id) || summary.is_empty() {
            continue;
        }
        let name = text(&session["title"]);
        written.push(Written {
            path: format!("sessions/{id}.md"),
            title: title(if name.is_empty() { "Conversa" } else { &name }),
            body: clip(&redact(&summary), 6000),
            kind: NoteKind::Session,
            session_id: Some(id),
        });
    }
    removed.extend(listed(&data["remove"]));
    // Uma página escrita agora nunca é apagada, mesmo que a IA também a tenha listado.
    let kept: HashSet<&str> = written.iter().map(|w| w.path.as_str()).collect();
    let mut seen = HashSet::new();
    removed.retain(|p| !kept.contains(p.as_str()) && seen.insert(p.clone()));
    if kept.is_empty() && known.len() >= 3 && removed.len() * 10 > known.len() * 9 {
        bail!("A IA quis apagar quase todas as memórias deste lote; nada foi mudado.");
    }
    Ok(Reply { written, removed })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(path: &str) -> Note {
        Note { path: path.into(), kind: NoteKind::Insight, ..Default::default() }
    }

    #[test]
    fn replies_only_touch_what_was_sent() {
        let known = [note("_rules/ttl.md")];
        let reply = r#"Pronto.
```json
{"pages":[{"type":"rule","title":"TTL","body":"Use _MS.\n```rust\nx\n```","path":"_rules/ttl.md"},
 {"type":"gotcha","title":"TTL em segundos","body":"Expirava.","path":"../fora.md"},
 {"type":"nonsense","title":"x","body":"y"},{"type":"decision","title":"sem corpo","body":""}],
 "sessions":[{"id":"s1","title":"Login","summary":"Corrigiu."},{"id":"outra","summary":"não"}],
 "remove":["nao/existe.md","_rules/ttl.md"]}
```"#;
        let out = parse(reply, &["s1".to_owned()].into(), &known).unwrap();
        let paths: Vec<&str> = out.written.iter().map(|w| w.path.as_str()).collect();
        assert_eq!(paths, ["_rules/ttl.md", "gotchas/ttl-em-segundos.md", "sessions/s1.md"]);
        assert!(out.removed.is_empty());
        assert!(parse("sem json", &HashSet::new(), &[]).unwrap_err().to_string().contains("JSON"));

        let known = [note("a"), note("b"), note("c")];
        let wipe = r#"{"pages":[],"remove":["a","b","c"]}"#;
        assert!(parse(wipe, &HashSet::new(), &known).unwrap_err().to_string().contains("quase todas"));
    }
}
