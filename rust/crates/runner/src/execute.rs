//! Uma execução com o VeSTA fechado: o mesmo ciclo de correção e conferência do app, gravado em `runs/`.

use std::{fs, path::Path, time::Duration};

use anyhow::{Result, bail};
use serde_json::{Value, json};
use vesta_ai::Turn;
use vesta_contract::{
    agents::*,
    ai::{Mode, Provider},
    new_id, now,
};

use crate::{
    ai::{Call, Reply, Usage, ask},
    folder::{Runner, lock},
    records::{Brief, Installed, PlaceRun, Running, write_json},
};

const MAX_RECORDS: usize = 60;
const MAX_TEXT: usize = 20_000;
const MAX_ERROR: usize = 400;
const DEFAULT_TIMEOUT_MIN: u64 = 60;

/// O que os turnos de uma execução produziram.
#[derive(Default)]
struct Turns {
    reply: Reply,
    attempts: u32,
    check: Option<CheckResult>,
    outcome: Option<Outcome>,
    lessons: Vec<String>,
    usage: Option<Usage>,
}

impl Runner {
    /// Roda o agent `slug` agora. A resposta é a mesma JSON do executor em Node.
    pub async fn run(&self, slug: &str, trigger: &str) -> Result<Value> {
        let installed = self.agent(slug)?;
        let dir = self.dir(slug)?;
        let Some(_lock) = lock(&dir) else {
            return Ok(json!({ "slug": slug, "skipped": "já está rodando" }));
        };
        let (id, at) = (new_id(), now());
        let running = Running { pid: std::process::id(), at, run_id: id.clone() };
        write_json(&dir.join("running.json"), &running)?;

        let mut turns = Turns { attempts: 1, ..Default::default() };
        if let Err(e) = self.turns(&dir, &installed, at, &mut turns).await {
            turns.reply.error = format!("{e:#}");
        }
        let Turns { reply, attempts, check, outcome, lessons, usage } = turns;
        let outcome = match outcome.filter(|_| reply.error.is_empty()) {
            Some(outcome) => outcome,
            None => Outcome { status: RunStatus::Error, verdict: None, error: reply.error },
        };
        let package = installed.package;
        let record = PlaceRun {
            id,
            at,
            ended_at: now(),
            trigger: trigger.into(),
            status: outcome.status,
            verdict: outcome.verdict,
            attempts,
            check,
            summary: summary_of(&reply.text),
            error: outcome.error.chars().take(MAX_ERROR).collect(),
            suggestion: suggestion_of(&reply.text).unwrap_or_default(),
            text: reply.text.chars().take(MAX_TEXT).collect(),
            lessons,
            usage,
            provider: package.provider,
            model: package.model,
            hash: package.hash,
        };
        write_json(&dir.join("runs").join(format!("{at:014}-{}.json", record.id)), &record)?;
        for old in self.run_files(slug).into_iter().skip(MAX_RECORDS) {
            // Uma que não sai agora sai na próxima.
            let _ = fs::remove_file(old);
        }
        fs::remove_file(dir.join("running.json"))?;
        Ok(json!({ "slug": slug, "run": Brief::from(&record) }))
    }

    /// O agent como as regras o enxergam: o pacote, as lições dele e o que aconteceu aqui.
    fn as_agent(&self, installed: &Installed) -> Agent {
        let p = &installed.package;
        let kept =
            |text: &String| Lesson { text: text.clone(), status: LessonStatus::Kept, ..Default::default() };
        let runs = self.records(&installed.slug, 20).into_iter().map(|r| Run {
            at: r.at,
            status: r.status,
            summary: r.summary,
            error: r.error,
            ..Default::default()
        });
        Agent {
            name: p.name.clone(),
            prompt: p.prompt.clone(),
            provider: p.provider,
            model: p.model.clone(),
            mode: p.mode,
            skills: false,
            lessons: p.lessons.iter().map(kept).collect(),
            criteria: p.criteria.clone(),
            check: p.check,
            runs: runs.collect(),
            ..Default::default()
        }
    }

    async fn turns(&self, dir: &Path, installed: &Installed, at: i64, turns: &mut Turns) -> Result<()> {
        let package = &installed.package;
        let provider = package.provider;
        if self.ai_exe(provider).is_none() {
            bail!("{} não está instalado neste lugar", provider.name());
        }
        let config = self.config();
        let skills: Vec<SkillText> = installed
            .skill_names
            .iter()
            .filter_map(|name| {
                let body = fs::read_to_string(dir.join("skills").join(format!("{name}.md"))).ok()?;
                Some(SkillText { name: name.clone(), body })
            })
            .collect();
        let agent = self.as_agent(installed);
        let context =
            PromptContext { project_name: &package.project_name, skills: &skills, standalone: true };
        let prompt = build_prompt(&agent, at, &context);
        let own = package.cwd.as_deref().map(Path::new).filter(|p| p.is_dir());
        let env = config.get("path").and_then(Value::as_str).map(|p| ("PATH".to_owned(), p.to_owned()));
        let minutes = config.get("timeoutMin").and_then(Value::as_u64).filter(|m| *m > 0);
        let call = Call {
            cwd: own.map_or_else(|| dir.join("work"), Path::to_owned),
            env: env.into_iter().collect(),
            timeout: Duration::from_secs(60 * minutes.unwrap_or(DEFAULT_TIMEOUT_MIN)),
        };
        let checks = agent.check && !agent.criteria.is_empty();
        let mut next = prompt.clone();
        loop {
            let turn = turn_of(&call, provider, &agent.model, agent.mode, next);
            turns.reply = ask(&self.ai, turn, call.timeout, &mut turns.usage).await;
            if !turns.reply.error.is_empty() {
                return Ok(());
            }
            let text = turns.reply.text.clone();
            for lesson in lessons_of(&text) {
                if turns.lessons.len() < 4 && !turns.lessons.iter().any(|l| same_lesson(l, &lesson)) {
                    turns.lessons.push(lesson);
                }
            }
            let mut step = after_reply(&text, turns.attempts, checks);
            let mut checked = false;
            if step == Step::Check {
                let (result, note) = self.check(&call, &agent, &package.project_name, &text, turns).await;
                turns.check = Some(result);
                checked = true;
                step = after_check(result, note, turns.attempts);
            }
            match step {
                Step::Retry { reason } => {
                    turns.attempts += 1;
                    let retry = retry_prompt(&reason, turns.attempts, checked);
                    next = follow_up_prompt(&prompt, &text, &retry);
                }
                // Conferência sem falha deixa valer o veredito do próprio agent.
                Step::Finish(outcome) => {
                    let failed = turns.check == Some(CheckResult::Failed);
                    turns.outcome = Some(if checked && !failed { outcome_of(&text) } else { outcome });
                    return Ok(());
                }
                Step::Check => unreachable!("a conferência já virou outro passo"),
            }
        }
    }

    /// Numa cópia descartável com acesso total quando dá; senão só lendo a pasta de verdade.
    async fn check(
        &self,
        call: &Call,
        agent: &Agent,
        project_name: &str,
        answer: &str,
        turns: &mut Turns,
    ) -> (CheckResult, String) {
        let copy = vesta_copy::make(&call.cwd, &self.temp).ok();
        let prompt = check_prompt(agent, answer, project_name, copy.is_some());
        let mode = if copy.is_some() { Mode::Edit } else { Mode::Read };
        let mut turn = turn_of(call, agent.provider, &check_model(agent), mode, prompt);
        if let Some(copy) = &copy {
            turn.cwd.clone_from(&copy.dir);
        }
        let reply = ask(&self.ai, turn, call.timeout, &mut turns.usage).await;
        check_of(&reply.text)
    }
}

fn turn_of(call: &Call, provider: Provider, model: &str, mode: Mode, prompt: String) -> Turn {
    Turn {
        provider,
        model: model.into(),
        prompt: prompt.into(),
        cwd: call.cwd.clone(),
        mode,
        env: call.env.clone(),
        ..Default::default()
    }
}
