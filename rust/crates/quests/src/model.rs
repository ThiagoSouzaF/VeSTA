//! As regras puras do plano de uma quest: formar etapas, o grafo de dependências e o diário.

use std::collections::HashSet;

use anyhow::{Result, bail};
use vesta_contract::{
    ai::{Mode, Provider},
    now,
    quests::*,
};

const MAX_LOG: usize = 200;
pub const MAX_RESULT: usize = 1500;
const MAX_TEXT: usize = 8000;

/// Sem `\r`, no máximo `max` caracteres e sem espaços nas pontas.
pub fn text(value: &str, max: usize) -> String {
    let cut: String = value.replace("\r\n", "\n").chars().take(max).collect();
    cut.trim().to_owned()
}

/// Corta marcando com reticências; `keep_end` guarda o fim.
pub fn clip(value: &str, max: usize, keep_end: bool) -> String {
    let len = value.chars().count();
    if len <= max {
        return value.to_owned();
    }
    if keep_end {
        format!("…{}", value.chars().skip(len - max + 1).collect::<String>())
    } else {
        format!("{}…", value.chars().take(max - 1).collect::<String>())
    }
}

pub fn parallel(wanted: Option<u32>) -> u32 {
    wanted.filter(|n| *n > 0).unwrap_or(2).min(6)
}

/// Uma etapa nova e bem formada a partir do que foi pedido; `i` é a posição no plano.
pub fn new_step(spec: &StepSpec, i: usize) -> Step {
    let field = |value: &Option<String>, max| text(value.as_deref().unwrap_or_default(), max);
    let or = |value: String, fallback: String| if value.is_empty() { fallback } else { value };
    let kind = spec.kind.unwrap_or_default();
    let provider = spec.provider.unwrap_or_default();
    let mut mode = spec.mode.unwrap_or(if kind == StepKind::Review { Mode::Read } else { Mode::Edit });
    if provider == Provider::Drael && mode == Mode::Ask {
        mode = Mode::Read;
    }
    let mut seen = HashSet::new();
    let depends_on = spec.depends_on.iter().flatten().map(|d| text(d, 40));
    Step {
        id: or(field(&spec.id, 40), format!("s{}", i + 1)),
        title: or(field(&spec.title, 120), format!("Etapa {}", i + 1)),
        instructions: field(&spec.instructions, MAX_TEXT),
        provider,
        model: field(&spec.model, 120),
        mode,
        depends_on: depends_on.filter(|d| !d.is_empty() && seen.insert(d.clone())).collect(),
        kind,
        ..Default::default()
    }
}

/// Ids únicos e dependências que existem e nunca apontam para a própria etapa.
pub fn new_plan(specs: &[StepSpec]) -> Vec<Step> {
    let mut steps: Vec<Step> = Vec::new();
    for spec in specs.iter().take(MAX_STEPS) {
        let mut step = new_step(spec, steps.len());
        while steps.iter().any(|s| s.id == step.id) {
            step.id.push('_');
        }
        steps.push(step);
    }
    let ids: HashSet<String> = steps.iter().map(|s| s.id.clone()).collect();
    for step in &mut steps {
        let own = step.id.clone();
        step.depends_on.retain(|d| *d != own && ids.contains(d));
    }
    steps
}

/// As etapas que fazem parte de um ciclo, ou dependem de um.
pub fn cycle_ids(steps: &[Step]) -> Vec<String> {
    let exists = |d: &String| steps.iter().any(|s| s.id == *d);
    let mut done: HashSet<&str> = HashSet::new();
    loop {
        let ready = steps.iter().find(|s| {
            !done.contains(s.id.as_str())
                && s.depends_on.iter().all(|d| done.contains(d.as_str()) || !exists(d))
        });
        match ready {
            Some(step) => done.insert(&step.id),
            None => break,
        };
    }
    steps.iter().filter(|s| !done.contains(s.id.as_str())).map(|s| s.id.clone()).collect()
}

/// Dependências primeiro; no resto, a ordem original. Supõe que não há ciclo.
pub fn topo_sort(mut pending: Vec<Step>) -> Vec<Step> {
    let ids: HashSet<String> = pending.iter().map(|s| s.id.clone()).collect();
    let mut placed: HashSet<String> = HashSet::new();
    let mut sorted = Vec::new();
    while !pending.is_empty() {
        let next =
            pending.iter().position(|s| s.depends_on.iter().all(|d| placed.contains(d) || !ids.contains(d)));
        let step = pending.remove(next.unwrap_or(0));
        placed.insert(step.id.clone());
        sorted.push(step);
    }
    sorted
}

/// Por que este plano não pode rodar.
pub fn validate(steps: &[Step]) -> Result<()> {
    if steps.is_empty() {
        bail!("Adicione ao menos uma etapa.");
    }
    if steps.len() > MAX_STEPS {
        bail!("No máximo {MAX_STEPS} etapas.");
    }
    let ids: HashSet<&str> = steps.iter().map(|s| s.id.as_str()).collect();
    if ids.len() != steps.len() {
        bail!("Há etapas com o mesmo identificador.");
    }
    for step in steps {
        if step.title.trim().is_empty() {
            bail!("Toda etapa precisa de um título.");
        }
        if step.instructions.trim().is_empty() {
            bail!("A etapa \"{}\" precisa de instruções.", step.title);
        }
        if step.depends_on.iter().any(|d| !ids.contains(d.as_str())) {
            bail!("A etapa \"{}\" depende de uma etapa que não existe.", step.title);
        }
    }
    let cycle = cycle_ids(steps);
    if !cycle.is_empty() {
        bail!("As dependências formam um ciclo ({}).", cycle.join(", "));
    }
    Ok(())
}

pub fn log(q: &mut Quest, message: impl AsRef<str>) {
    q.log.push(LogEntry { at: now(), text: text(message.as_ref(), 400), ..Default::default() });
    let extra = q.log.len().saturating_sub(MAX_LOG);
    q.log.drain(..extra);
    q.updated_at = now();
}
