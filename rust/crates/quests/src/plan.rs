//! O que as IAs leem e escrevem numa quest: o pedido de plano e a leitura dele, o texto que abre cada etapa e o
//! resultado tirado da resposta.

use std::{collections::HashMap, sync::LazyLock};

use anyhow::{Result, anyhow, bail};
use regex::Regex;
use serde_json::Value;
use vesta_contract::{
    ai::{Connection, Mode, Provider},
    quests::*,
};

use crate::model::{self, MAX_RESULT, clip, cycle_ids, new_step, topo_sort, validate};

static FENCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"```([a-zA-Z]*)\s*\n([\s\S]*?)```").expect("regex fixa"));
/// Vírgula sobrando antes de fechar: o deslize mais comum.
static TRAILING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r",\s*([\]}])").expect("regex fixa"));
static RESULT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(#{1,6})\s*\**\s*resultado\b").expect("regex fixa"));
static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(#{1,6})\s+\S").expect("regex fixa"));

fn strengths(provider: Provider) -> &'static str {
    match provider {
        Provider::Claude => "raciocínio profundo, refatoração, revisão de código e textos claros",
        Provider::Codex => "implementação rápida de código, testes e correções pontuais",
        Provider::OpenCode => "tarefas gerais de código e automação com o modelo configurado no OpenCode",
        Provider::Drael => "consulta e análise com o harness nativo Drael (somente leitura/consulta)",
    }
}

/// Os trechos da resposta que podem ser o JSON: blocos cercados (```json primeiro) e o maior {...} ou [...].
fn candidates(reply: &str) -> Vec<&str> {
    let mut fenced: Vec<(bool, &str)> = FENCE
        .captures_iter(reply)
        .map(|c| (c[1].eq_ignore_ascii_case("json"), c.get(2).expect("o grupo existe no padrão").as_str()))
        .collect();
    fenced.sort_by_key(|(json, _)| !*json);
    let mut out: Vec<&str> = fenced.into_iter().map(|(_, body)| body).collect();
    for (open, close) in [('{', '}'), ('[', ']')] {
        if let (Some(a), Some(b)) = (reply.find(open), reply.rfind(close))
            && b > a
        {
            out.push(&reply[a..=b]);
        }
    }
    out
}

fn steps_of(json: &str) -> Option<Vec<Value>> {
    let value: Value = serde_json::from_str(json)
        .or_else(|_| serde_json::from_str(&TRAILING.replace_all(json, "$1")))
        .ok()?;
    let list = match value {
        Value::Array(list) => list,
        Value::Object(mut map) => match map.remove("steps").or_else(|| map.remove("etapas"))? {
            Value::Array(list) => list,
            _ => return None,
        },
        _ => return None,
    };
    (!list.is_empty()).then_some(list)
}

fn first<'a>(step: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|k| step.get(*k).filter(|v| !v.is_null()))
}

fn word(step: &Value, keys: &[&str]) -> String {
    match first(step, keys) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// Resposta de quem planejou -> etapas prontas e avisos. IA que não está instalada cede o lugar à primeira.
pub fn parse_plan(reply: &str, usable: &[Connection]) -> Result<(Vec<Step>, Vec<String>)> {
    let list = candidates(reply).into_iter().find_map(steps_of);
    let mut list = list.ok_or_else(|| anyhow!("A IA não devolveu um plano em JSON."))?;
    let mut warnings = Vec::new();
    if list.len() > MAX_STEPS {
        warnings.push(format!("O plano tinha {} etapas; mantive as primeiras {MAX_STEPS}.", list.len()));
    }
    list.truncate(MAX_STEPS);
    list.retain(Value::is_object);
    // A IA chama as etapas do jeito dela ("s1", "impl", um número): tudo vira s1, s2...
    let keys: HashMap<String, String> = list
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let key = word(s, &["id", "key", "ref"]);
            (if key.is_empty() { (i + 1).to_string() } else { key }, format!("s{}", i + 1))
        })
        .collect();
    let fallback = usable.first().map_or(Provider::Claude, |c| c.provider);
    let mut steps = Vec::new();
    for (i, raw) in list.iter().enumerate() {
        let id = format!("s{}", i + 1);
        let title = word(raw, &["title"]);
        let mut named = word(raw, &["provider", "ia"]).to_lowercase();
        if named == "chatgpt" || named == "openai" {
            named = "codex".into();
        }
        let found = usable.iter().find(|c| c.provider.id() == named);
        if found.is_none() && !named.is_empty() && !usable.is_empty() {
            let label = if title.is_empty() { format!("Etapa {}", i + 1) } else { title.clone() };
            warnings.push(format!("\"{label}\": {named} indisponível, usando {}.", fallback.id()));
        }
        let provider = found.map_or(fallback, |c| c.provider);
        let mut chosen = model::text(&word(raw, &["model"]), 120);
        let models = usable.iter().find(|c| c.provider == provider).map(|c| &c.models);
        if models.is_some_and(|m| !m.is_empty() && !m.contains(&chosen)) {
            chosen.clear();
        }
        let deps = first(raw, &["dependsOn", "depends_on", "deps"]).and_then(Value::as_array);
        let deps = deps.into_iter().flatten().filter_map(|d| {
            let key = d.as_str().map_or_else(|| d.to_string(), str::to_owned);
            keys.get(&key).filter(|k| **k != id).cloned()
        });
        let review = word(raw, &["kind"]) == "review" || word(raw, &["tipo"]) == "review";
        let spec = StepSpec {
            id: Some(id.clone()),
            title: Some(title),
            instructions: Some(word(raw, &["instructions"])),
            provider: Some(provider),
            model: Some(chosen),
            mode: first(raw, &["mode"]).and_then(|m| serde_json::from_value::<Mode>(m.clone()).ok()),
            depends_on: Some(deps.collect()),
            kind: Some(if review { StepKind::Review } else { StepKind::Work }),
        };
        steps.push(new_step(&spec, i));
    }
    let cycle = cycle_ids(&steps);
    if !cycle.is_empty() {
        bail!("O plano tem dependências em ciclo ({}).", cycle.join(", "));
    }
    let sorted = topo_sort(steps);
    validate(&sorted).map_err(|e| anyhow!("Plano inválido: {e}"))?;
    Ok((sorted, warnings))
}

fn join(blocks: impl IntoIterator<Item = String>) -> String {
    blocks.into_iter().filter(|b| !b.is_empty()).collect::<Vec<_>>().join("\n\n")
}

fn guidelines(q: &Quest) -> String {
    if q.guidelines.is_empty() { String::new() } else { format!("## Diretrizes\n{}", q.guidelines) }
}

pub fn plan_prompt(q: &Quest, usable: &[Connection]) -> String {
    let lines: Vec<String> = usable
        .iter()
        .map(|c| {
            let models = c.models.iter().take(8).map(String::as_str).collect::<Vec<_>>().join(", ");
            let models = if models.is_empty() { models } else { format!(" (modelos: {models})") };
            format!("- {}: {}{models}", c.provider.id(), strengths(c.provider))
        })
        .collect();
    join([
        "Você é o planejador de uma \"quest\" no VeSTA: várias IAs trabalham juntas num objetivo. Não edite nada; só planeje.".into(),
        format!("## Objetivo\n{}", q.goal),
        guidelines(q),
        format!("## IAs disponíveis (use apenas estas)\n{}", lines.join("\n")),
        format!(
            "## Como planejar\n\
             - No máximo {MAX_STEPS} etapas, cada uma pequena, verificável e com instruções completas (a IA da etapa não vê esta conversa).\n\
             - Use \"dependsOn\" para etapas que precisam do resultado de outras; etapas independentes rodam em paralelo.\n\
             - Quando fizer sentido, inclua uma etapa kind \"review\" feita por uma IA DIFERENTE da que implementou, em mode \"read\" ou \"edit\" conforme precise corrigir.\n\
             - \"mode\": \"edit\" (pode editar arquivos) ou \"read\" (só consulta). \"model\" pode ficar vazio (padrão da conta).\n\
             - Os resultados das etapas anteriores chegam às seguintes automaticamente."
        ),
        "## Formato\nResponda com uma frase curta e UM bloco ```json exatamente neste formato:\n```json\n{\"steps\":[{\"id\":\"s1\",\"title\":\"...\",\"instructions\":\"...\",\"provider\":\"claude\",\"model\":\"\",\"mode\":\"edit\",\"kind\":\"work\",\"dependsOn\":[]},{\"id\":\"s2\",\"title\":\"Revisar\",\"instructions\":\"...\",\"provider\":\"codex\",\"model\":\"\",\"mode\":\"read\",\"kind\":\"review\",\"dependsOn\":[\"s1\"]}]}\n```".into(),
    ])
}

/// O resultado que vai para as próximas etapas: a seção "## Resultado" da resposta, senão o fim do texto.
pub fn extract_result(reply: &str) -> String {
    let reply = reply.replace("\r\n", "\n");
    let lines: Vec<&str> = reply.split('\n').collect();
    let found = lines.iter().enumerate().rev().find_map(|(i, l)| Some((i, RESULT.captures(l)?[1].len())));
    if let Some((start, level)) = found {
        let rest = &lines[start + 1..];
        let end = rest.iter().position(|l| HEADING.captures(l).is_some_and(|c| c[1].len() <= level));
        let body = rest[..end.unwrap_or(rest.len())].join("\n");
        if !body.trim().is_empty() {
            return clip(body.trim(), MAX_RESULT, false);
        }
    }
    clip(reply.trim(), MAX_RESULT, true)
}

fn handoff(q: &Quest, step: &Step) -> String {
    join(step.depends_on.iter().filter_map(|id| q.step(id)).map(|d| {
        let result = match (d.status, d.result.as_str()) {
            (StepStatus::Skipped, _) => "(etapa pulada)",
            (_, "") => "(sem resultado)",
            (_, result) => result,
        };
        format!("### {} ({})\n{result}", d.title, d.provider.id())
    }))
}

/// A mensagem que abre o chat de uma etapa.
pub fn step_prompt(q: &Quest, step: &Step) -> String {
    let before = handoff(q, step);
    let review = if step.kind == StepKind::Review { " (revisão)" } else { "" };
    join([
        "Você faz parte de uma quest do VeSTA, em que várias IAs trabalham juntas num objetivo.".into(),
        format!("## Objetivo da quest: {}\n{}", q.title, q.goal),
        guidelines(q),
        if before.is_empty() { before } else { format!("## Resultados das etapas anteriores (handoff)\n{before}") },
        format!("## Sua etapa: {}{review}\n{}", step.title, step.instructions),
        "Faça somente esta etapa. Ao terminar, encerre com uma seção `## Resultado` curta (até ~10 linhas): o que foi feito, arquivos tocados e o que a próxima etapa precisa saber.".into(),
    ])
}
