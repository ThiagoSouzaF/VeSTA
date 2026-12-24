//! Os pedidos do teste de uma proposta e a leitura das respostas (os evals do skill-creator, pequenos).

use serde_json::Value;
use vesta_contract::refine::{JudgedCase, TestCase, Winner};

use crate::engine::clean_tests;

pub const TRIGGERS: usize = 8;
const CLIP_ANSWER: usize = 4000;

/// Um pedido curto que deveria (ou não) fazer a IA carregar a skill.
pub struct Trigger {
    pub pedido: String,
    pub deve: bool,
}

/// O primeiro JSON de uma resposta: um bloco ```json, ou do primeiro `{` ou `[` ao último `}` ou `]`.
pub fn parse_json(text: &str) -> Option<Value> {
    let block = text.split_once("```").and_then(|(_, rest)| {
        let (lang, body) = rest.split_once('\n')?;
        let lang = lang.trim().to_ascii_lowercase();
        (lang.is_empty() || lang == "json").then(|| body.split_once("```"))?.map(|(json, _)| json)
    });
    // Vale o que abre primeiro: uma lista de objetos começa com "[", não com o primeiro "{".
    let mut spans: Vec<(usize, usize)> = [('{', '}'), ('[', ']')]
        .iter()
        .filter_map(|(open, close)| Some((text.find(*open)?, text.rfind(*close)?)))
        .filter(|(a, b)| b > a)
        .collect();
    spans.sort_unstable();
    let tries = block.into_iter().chain(spans.iter().map(|(a, b)| &text[*a..=*b]));
    tries.filter_map(|t| serde_json::from_str(t).ok()).next()
}

/// O item de número `i + 1` de uma lista; sem número, o da mesma posição.
fn item(list: &Value, i: usize) -> &Value {
    let numbered = list.as_array().into_iter().flatten().find(|v| {
        let n = &v["pedido"];
        n.as_u64().or_else(|| n.as_str()?.parse().ok()) == Some(i as u64 + 1)
    });
    numbered.unwrap_or(&list[i])
}

pub fn plan(name: &str, text: &str, tests: bool, triggers: bool) -> String {
    let mut want = Vec::new();
    if tests {
        want.push("\"testes\": 3 pedidos realistas, variados, que a skill deve atender, cada um com \"esperado\" (o que uma boa resposta faz)".to_owned());
    }
    if triggers {
        want.push(format!(
            "\"gatilhos\": {TRIGGERS} pedidos curtos e realistas, metade que deveria fazer a IA carregar esta skill (\"deve\": true) e metade parecidos no assunto mas que não precisam dela (\"deve\": false)"
        ));
    }
    [
        format!("Você prepara um teste da skill /{name}. Não execute a skill, não use ferramentas: só responda com JSON."),
        format!("<skill>\n{text}\n</skill>"),
        format!("Devolva um único bloco ```json com {}.", want.join(" e ")),
        r#"Formato: {"testes":[{"pedido":"...","esperado":"..."}],"gatilhos":[{"pedido":"...","deve":true}]}"#.into(),
    ]
    .join("\n\n")
}

pub fn read_plan(reply: &str) -> (Vec<TestCase>, Vec<Trigger>) {
    let json = parse_json(reply).unwrap_or_default();
    let triggers = json["gatilhos"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|g| Trigger {
            pedido: g["pedido"].as_str().unwrap_or_default().trim().chars().take(400).collect(),
            deve: g["deve"] == true,
        })
        .filter(|g| !g.pedido.is_empty())
        .take(TRIGGERS)
        .collect();
    (clean_tests(&json["testes"]), triggers)
}

/// Uma resposta com uma versão da skill. Nada roda: a IA diz o que faria.
pub fn trial(body: &str, pedido: &str) -> String {
    [
        "Você está num teste de uma skill. Siga a skill abaixo para atender ao pedido, como faria de verdade, mas sem mudar nada: não edite arquivos e não rode comandos que alterem algo. Se a skill mandar rodar ou criar algo, mostre exatamente o que faria e o resultado que entregaria.".to_owned(),
        format!("<skill>\n{body}\n</skill>"),
        format!("Pedido: {pedido}"),
    ]
    .join("\n\n")
}

fn clip_answer(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(CLIP_ANSWER) {
        Some((at, _)) => format!("{}\n[…]", &text[..at]),
        None => text.to_owned(),
    }
}

/// O juiz vê cada par como A e B numa ordem que não diz qual é qual. `flips[i]`: a proposta é a A.
pub fn judge(cases: &[TestCase], answers: &[(String, String)], flips: &[bool]) -> String {
    let mut blocks = vec![
        "Você é um juiz imparcial. Para cada pedido abaixo há duas respostas, A e B, de duas versões de uma mesma skill. Diga qual atende melhor ao pedido e ao que se espera dele (correção, completude, clareza, seguir o que foi pedido). Se forem equivalentes, diga empate. Não use ferramentas.".to_owned(),
    ];
    for (i, ((case, (atual, proposta)), flip)) in cases.iter().zip(answers).zip(flips).enumerate() {
        let (a, b) = if *flip { (proposta, atual) } else { (atual, proposta) };
        let expected = match case.esperado.as_str() {
            "" => String::new(),
            e => format!("\nEsperado: {e}"),
        };
        blocks.push(format!(
            "## Pedido {}\n{}{expected}\n### Resposta A\n{}\n### Resposta B\n{}",
            i + 1,
            case.pedido,
            clip_answer(a),
            clip_answer(b)
        ));
    }
    blocks.push(
        r#"Responda só com um bloco ```json: [{"pedido":1,"vencedor":"A|B|empate","motivo":"uma frase"}]"#
            .into(),
    );
    blocks.join("\n\n")
}

pub fn read_judge(reply: &str, cases: &[TestCase], flips: &[bool]) -> Vec<JudgedCase> {
    let json = parse_json(reply).unwrap_or_default();
    let list = if json.is_array() { &json } else { &json["resultados"] };
    cases
        .iter()
        .zip(flips)
        .enumerate()
        .map(|(i, (case, flip))| {
            let verdict = item(list, i);
            let winner = match verdict["vencedor"].as_str().unwrap_or_default().trim() {
                "A" | "a" if *flip => Winner::Proposta,
                "A" | "a" => Winner::Atual,
                "B" | "b" if *flip => Winner::Atual,
                "B" | "b" => Winner::Proposta,
                _ => Winner::Empate,
            };
            JudgedCase {
                pedido: case.pedido.clone(),
                esperado: case.esperado.clone(),
                winner,
                motivo: verdict["motivo"].as_str().unwrap_or_default().chars().take(300).collect(),
            }
        })
        .collect()
}

/// A IA escolheria esta skill? Ela vê o catálogo (nome e descrição) como num chat de verdade.
pub fn route(catalog: &[(String, String)], triggers: &[Trigger]) -> String {
    let skills: Vec<String> = catalog.iter().map(|(n, d)| format!("- {n}: {d}")).collect();
    let asks: Vec<String> =
        triggers.iter().enumerate().map(|(i, t)| format!("{}. {}", i + 1, t.pedido)).collect();
    [
        "Antes de responder a um pedido, você pode carregar uma das skills abaixo (pelo nome) se ela servir para ele; senão, nenhuma. Para cada pedido, diga qual carregaria. Não responda aos pedidos e não use ferramentas.".to_owned(),
        format!("## Skills disponíveis\n{}", skills.join("\n")),
        format!("## Pedidos\n{}", asks.join("\n")),
        r#"Responda só com um bloco ```json: [{"pedido":1,"skill":"nome ou null"}]"#.into(),
    ]
    .join("\n\n")
}

/// Para cada pedido, `true` quando a IA fez o certo: escolheu a skill quando devia, deixou quando não.
pub fn read_route(reply: &str, triggers: &[Trigger], name: &str) -> Vec<bool> {
    let json = parse_json(reply).unwrap_or_default();
    triggers
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let picked = item(&json, i)["skill"].as_str().unwrap_or_default();
            (picked.strip_prefix('/').unwrap_or(picked) == name) == t.deve
        })
        .collect()
}
