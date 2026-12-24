//! Mudanças no plano enquanto a quest vive: valida tudo primeiro, altera por último.

use anyhow::{Result, bail};
use vesta_contract::{
    ai::{Connection, Mode, Provider},
    quests::*,
};

use crate::model::{self, cycle_ids, log, new_step, validate};

/// As IAs que podem participar.
pub fn usable(connections: Vec<Connection>) -> Vec<Connection> {
    let mut list: Vec<Connection> = connections.into_iter().filter(|c| c.exe.is_some()).collect();
    list.sort_by_key(|c| c.provider);
    list
}

fn editable(q: &Quest) -> Result<()> {
    if matches!(q.status, QuestStatus::Done | QuestStatus::Cancelled | QuestStatus::Failed) {
        bail!("Esta quest já terminou: o plano não pode mais ser editado");
    }
    Ok(())
}

fn find<'a>(q: &'a Quest, id: &str) -> Result<&'a Step> {
    match q.step(id) {
        Some(step) => Ok(step),
        None => bail!("Etapa não encontrada nesta quest: {id}"),
    }
}

fn check_provider(provider: Provider, usable: &[Connection]) -> Result<()> {
    if usable.iter().all(|c| c.provider != provider) {
        bail!("{} não está instalada. Confira as Conexões.", provider.id());
    }
    Ok(())
}

/// O Claude também aceita apelidos e ids completos que não estão na lista que o app conhece.
fn alias(model: &str) -> bool {
    let lower = model.to_lowercase();
    ["haiku", "sonnet", "opus", "fable"].contains(&lower.as_str()) || lower.starts_with("claude-")
}

fn check_model(provider: Provider, model: &str, usable: &[Connection]) -> Result<()> {
    let models = usable.iter().find(|c| c.provider == provider).map(|c| &c.models);
    let known = models.is_none_or(|m| m.is_empty() || m.iter().any(|m| m == model));
    if model.is_empty() || known || (provider == Provider::Claude && alias(model)) {
        return Ok(());
    }
    let list: Vec<&str> = models.into_iter().flatten().take(8).map(String::as_str).collect();
    bail!("Modelo \"{model}\" não existe em {} (disponíveis: {})", provider.id(), list.join(", "));
}

fn check_mode(provider: Provider, mode: Option<Mode>) -> Result<()> {
    if provider == Provider::Drael && mode == Some(Mode::Ask) {
        bail!("O Drael não aceita o modo ask; use read ou edit");
    }
    Ok(())
}

fn check_deps(q: &Quest, deps: &[String]) -> Result<()> {
    match deps.iter().find(|d| q.step(d).is_none()) {
        Some(missing) => bail!("A etapa depende de \"{missing}\", que não existe"),
        None => Ok(()),
    }
}

fn via(by: &str) -> String {
    if by.is_empty() { String::new() } else { format!(" ({by})") }
}

/// Só etapa que não começou (ou falhou). Quem falhou e troca de IA esquece o chat: a próxima tentativa abre outro.
pub fn update_step(q: &mut Quest, id: &str, change: StepSpec, usable: &[Connection], by: &str) -> Result<()> {
    editable(q)?;
    let step = find(q, id)?.clone();
    let refusal = match step.status {
        StepStatus::Running => {
            Some("está rodando: pare o chat da etapa (ou espere terminar) antes de mudá-la")
        }
        StepStatus::Done => Some("já foi concluída e não pode mais ser alterada"),
        StepStatus::Skipped => Some("foi pulada e não pode mais ser alterada"),
        _ => None,
    };
    if let Some(refusal) = refusal {
        bail!("A etapa \"{}\" {refusal}", step.title);
    }
    let provider = change.provider.unwrap_or(step.provider);
    if change.provider.is_some() {
        check_provider(provider, usable)?;
    }
    let switched = provider != step.provider;
    let mut model = match change.model {
        Some(model) => model::text(&model, 120),
        None if switched => String::new(),
        None => step.model.clone(),
    };
    if provider == Provider::Drael {
        model.clear();
    }
    check_model(provider, &model, usable)?;
    check_mode(provider, change.mode)?;
    for (value, what) in [(&change.title, "um título"), (&change.instructions, "instruções")] {
        if value.as_ref().is_some_and(|v| v.trim().is_empty()) {
            bail!("A etapa precisa de {what}");
        }
    }
    if let Some(deps) = &change.depends_on {
        if deps.iter().any(|d| d == id) {
            bail!("Uma etapa não pode depender dela mesma");
        }
        check_deps(q, deps)?;
    }
    let spec = StepSpec {
        id: Some(step.id.clone()),
        title: change.title.or(Some(step.title.clone())),
        instructions: change.instructions.or(Some(step.instructions.clone())),
        provider: Some(provider),
        model: Some(model),
        mode: Some(change.mode.unwrap_or(step.mode)),
        depends_on: change.depends_on.or(Some(step.depends_on.clone())),
        kind: Some(step.kind),
    };
    let next = new_step(&spec, 0);
    let plan: Vec<Step> =
        q.steps.iter().map(|s| if s.id == next.id { next.clone() } else { s.clone() }).collect();
    let cycle = cycle_ids(&plan);
    if !cycle.is_empty() {
        bail!("As dependências formariam um ciclo ({})", cycle.join(", "));
    }
    let changes = describe(&step, &next);
    if changes.is_empty() {
        return Ok(());
    }
    let target = q.steps.iter_mut().find(|s| s.id == id).expect("a etapa foi achada acima");
    (target.provider, target.model, target.mode) = (next.provider, next.model, next.mode);
    (target.title, target.instructions, target.depends_on) = (next.title, next.instructions, next.depends_on);
    if target.status == StepStatus::Error && switched {
        target.chat_id = None;
    }
    log(q, format!("Etapa \"{}\" alterada{}: {}.", step.title, via(by), changes.join("; ")));
    Ok(())
}

fn describe(old: &Step, new: &Step) -> Vec<String> {
    let named = |m: &str| if m.is_empty() { "padrão".to_owned() } else { m.to_owned() };
    let mode = |m: Mode| format!("{m:?}").to_lowercase();
    let mut changes = Vec::new();
    if new.provider != old.provider {
        changes.push(format!("IA {} → {}", old.provider.id(), new.provider.id()));
    }
    if new.model != old.model {
        changes.push(format!("modelo {} → {}", named(&old.model), named(&new.model)));
    }
    if new.mode != old.mode {
        changes.push(format!("modo {} → {}", mode(old.mode), mode(new.mode)));
    }
    if new.title != old.title {
        changes.push(format!("título \"{}\"", new.title));
    }
    if new.instructions != old.instructions {
        changes.push("instruções".into());
    }
    if new.depends_on != old.depends_on {
        let deps = new.depends_on.join(", ");
        changes.push(format!("dependências: {}", if deps.is_empty() { "nenhuma".into() } else { deps }));
    }
    changes
}

/// Acrescenta uma etapa pendente. Ninguém depende dela ainda, então não há como formar ciclo.
pub fn add_step(q: &mut Quest, mut spec: StepSpec, usable: &[Connection], by: &str) -> Result<()> {
    editable(q)?;
    if q.steps.len() >= MAX_STEPS {
        bail!("No máximo {MAX_STEPS} etapas.");
    }
    let provider = spec.provider.or_else(|| usable.first().map(|c| c.provider)).unwrap_or_default();
    check_provider(provider, usable)?;
    if provider == Provider::Drael {
        spec.model = None;
    }
    check_model(provider, &model::text(spec.model.as_deref().unwrap_or_default(), 120), usable)?;
    check_mode(provider, spec.mode)?;
    check_deps(q, spec.depends_on.as_deref().unwrap_or_default())?;
    let mut n = q.steps.len() + 1;
    while q.step(&format!("s{n}")).is_some() {
        n += 1;
    }
    (spec.id, spec.provider) = (Some(format!("s{n}")), Some(provider));
    let step = new_step(&spec, q.steps.len());
    let line = format!("Etapa adicionada{}: \"{}\" ({}).", via(by), step.title, provider.id());
    let mut plan = q.steps.clone();
    plan.push(step);
    validate(&plan)?;
    q.steps = plan;
    log(q, line);
    Ok(())
}

/// Só etapa pendente. Quem esperava por ela herda as dependências dela, para nada ficar pendurado.
pub fn remove_step(q: &mut Quest, id: &str, by: &str) -> Result<()> {
    editable(q)?;
    let step = find(q, id)?.clone();
    if step.status != StepStatus::Pending {
        let hint = if step.status == StepStatus::Error { " (pule-a)" } else { "" };
        bail!("Só dá para remover etapas pendentes; \"{}\" está {}{hint}", step.title, step.status.name());
    }
    if q.steps.len() <= 1 {
        bail!("A quest precisa ter ao menos uma etapa");
    }
    let mut plan = q.steps.clone();
    plan.retain(|s| s.id != step.id);
    for other in plan.iter_mut().filter(|s| s.depends_on.contains(&step.id)) {
        other.depends_on.retain(|d| *d != step.id);
        for dep in &step.depends_on {
            if *dep != other.id && !other.depends_on.contains(dep) {
                other.depends_on.push(dep.clone());
            }
        }
    }
    validate(&plan)?;
    q.steps = plan;
    log(q, format!("Etapa removida{}: \"{}\".", via(by), step.title));
    Ok(())
}
