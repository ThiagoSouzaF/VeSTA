//! Os argumentos das operações de quests.

use vesta_contract::{
    ai::Provider,
    quests::{NewQuest, StepSpec},
};

use super::{Args, MAX_MODEL, invalid, valid_id};
use crate::refusal::Refusal;

const MAX_TITLE: usize = 120;
const MAX_BRIEF: usize = 8000;
const MAX_DEPENDS: usize = 40;
const MAX_PLAN_BYTES: usize = 100_000;

#[derive(Debug)]
pub enum QuestCall {
    Create(Box<NewQuest>),
    Replan { id: String, provider: Provider, model: String },
    Start { id: String, max_parallel: Option<u32> },
    Pause { id: String },
    Resume { id: String },
    Cancel { id: String },
    Retry { id: String, step: String },
    Skip { id: String, step: String },
    UpdateStep { id: String, step: String, change: Box<StepSpec> },
    AddStep { id: String, spec: Box<StepSpec> },
    RemoveStep { id: String, step: String },
}

fn parallel(args: &Args) -> Result<Option<u32>, Refusal> {
    let Some(value) = args.get("maxParallel") else { return Ok(None) };
    let n = value.as_u64().filter(|n| (1..=6).contains(n)).ok_or_else(|| invalid("maxParallel"))?;
    Ok(Some(n as u32))
}

/// Um texto que, se vier, não pode estar em branco.
fn filled(args: &Args, field: &str, max: usize) -> Result<Option<String>, Refusal> {
    let text = args.text(field, max)?;
    match &text {
        Some(t) if t.trim().is_empty() => Err(Refusal::new(400, format!("Campo obrigatório: {field}"))),
        _ => Ok(text),
    }
}

fn step(args: &Args) -> Result<StepSpec, Refusal> {
    let depends_on = match args.get("dependsOn") {
        None => None,
        Some(value) => {
            let list = value.as_array().filter(|l| l.len() <= MAX_DEPENDS);
            let ids = list.and_then(|l| l.iter().map(valid_id).collect::<Option<Vec<_>>>());
            Some(ids.ok_or_else(|| invalid("dependsOn"))?)
        }
    };
    Ok(StepSpec {
        title: filled(args, "title", MAX_TITLE)?,
        instructions: args.text("instructions", MAX_BRIEF)?,
        provider: args.provider("provider")?,
        model: args.text("model", MAX_MODEL)?,
        mode: args.mode()?,
        depends_on,
        ..Default::default()
    })
}

fn create(args: &Args) -> Result<NewQuest, Refusal> {
    let title = filled(args, "title", MAX_TITLE)?;
    let steps: Vec<StepSpec> = match args.get("steps") {
        None => Vec::new(),
        Some(v) if v.to_string().len() <= MAX_PLAN_BYTES => {
            serde_json::from_value(v.clone()).map_err(|_| invalid("steps"))?
        }
        Some(_) => return Err(invalid("steps")),
    };
    let planner = match args.get("plan") {
        None => None,
        Some(plan) => {
            let plan = Args(plan.as_object());
            let provider = plan.provider("provider")?.ok_or_else(|| invalid("plan"))?;
            Some((provider, plan.text("model", MAX_MODEL)?.unwrap_or_default()))
        }
    };
    Ok(NewQuest {
        title: title.ok_or_else(|| Refusal::new(400, "Campo obrigatório: title"))?,
        goal: args.text("goal", MAX_BRIEF)?.unwrap_or_default(),
        guidelines: args.text("guidelines", MAX_BRIEF)?.unwrap_or_default(),
        project_id: args.project()?,
        max_parallel: parallel(args)?,
        steps,
        planner,
        // Começar sozinha pularia a pergunta sobre o acesso completo.
        auto_start: false,
    })
}

/// `None`: não é uma operação de quest.
pub fn parse(method: &str, args: &Args) -> Result<Option<QuestCall>, Refusal> {
    let id = || args.id("id");
    let step_id = || args.id("stepId");
    Ok(Some(match method {
        "createQuest" => QuestCall::Create(Box::new(create(args)?)),
        "replan" => QuestCall::Replan {
            id: id()?,
            provider: args.provider("provider")?.ok_or_else(|| invalid("provider"))?,
            model: args.text("model", MAX_MODEL)?.unwrap_or_default(),
        },
        "startQuest" => QuestCall::Start { id: id()?, max_parallel: parallel(args)? },
        "pauseQuest" => QuestCall::Pause { id: id()? },
        "resumeQuest" => QuestCall::Resume { id: id()? },
        "cancelQuest" => QuestCall::Cancel { id: id()? },
        "retryStep" => QuestCall::Retry { id: id()?, step: step_id()? },
        "skipStep" => QuestCall::Skip { id: id()?, step: step_id()? },
        "updateStep" => {
            let change = step(args)?;
            if change == StepSpec::default() {
                return Err(Refusal::new(400, "Nada para alterar na etapa"));
            }
            QuestCall::UpdateStep { id: id()?, step: step_id()?, change: Box::new(change) }
        }
        "addStep" => {
            let spec = step(args)?;
            if spec.title.is_none() {
                return Err(Refusal::new(400, "Campo obrigatório: title"));
            }
            QuestCall::AddStep { id: id()?, spec: Box::new(spec) }
        }
        "removeStep" => QuestCall::RemoveStep { id: id()?, step: step_id()? },
        _ => return Ok(None),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn run(method: &str, args: Value) -> Result<Option<QuestCall>, u16> {
        parse(method, &Args(args.as_object())).map_err(|e| e.status)
    }

    #[test]
    fn quest_arguments_are_checked_and_nothing_extra_gets_through() {
        let bad = [
            ("createQuest", json!({ "title": " " })),
            ("createQuest", json!({ "title": "q", "maxParallel": 7 })),
            ("createQuest", json!({ "title": "q", "steps": [{ "mode": "root" }] })),
            ("createQuest", json!({ "title": "q", "steps": [{ "title": "a".repeat(MAX_PLAN_BYTES) }] })),
            ("updateStep", json!({ "id": "q", "stepId": "s1", "status": "done" })),
            ("addStep", json!({ "id": "q", "title": "t", "dependsOn": ["../x"] })),
        ];
        for (method, args) in bad {
            assert_eq!(run(method, args.clone()).unwrap_err(), 400, "{method} {args}");
        }
        let args = json!({ "title": "q", "autoStart": true, "plan": { "provider": "claude" } });
        let Ok(Some(QuestCall::Create(new))) = run("createQuest", args) else { panic!("não leu") };
        assert!(!new.auto_start);
    }
}
