//! O diário do agent: o que cada execução deixa (resultado, lições, sugestões) e o que se recupera ao abrir o app.

use super::{
    Agent, CheckResult, CriteriaSuggestion, Lesson, LessonStatus, MAX_LESSONS, MAX_RUNS, Outcome, Run,
    RunStatus, Suggestion, Trigger, criteria_of, lessons_of, outcome_of, review::MAX_LESSON,
    review::plain_line, suggestion_of, summary_of,
};
use crate::{new_id, places::PlaceRun, redact::redact};

const MAX_ERROR: usize = 400;

/// Como uma execução terminou.
#[derive(Clone, Debug)]
pub struct End {
    pub outcome: Outcome,
    /// A última resposta do agent.
    pub reply: String,
    pub check: Option<CheckResult>,
    pub stopped: bool,
}

impl End {
    pub fn error(error: impl Into<String>, reply: impl Into<String>) -> Self {
        let outcome = Outcome { status: RunStatus::Error, verdict: None, error: error.into() };
        Self { outcome, reply: reply.into(), check: None, stopped: false }
    }
}

/// A mesma lição, sem ligar para maiúsculas e espaços.
pub fn same_lesson(a: &str, b: &str) -> bool {
    plain_line(a, MAX_LESSON).to_lowercase() == plain_line(b, MAX_LESSON).to_lowercase()
}

fn clip_error(error: &str) -> String {
    redact(error).chars().take(MAX_ERROR).collect()
}

impl Agent {
    pub fn run_mut(&mut self, id: &str) -> Option<&mut Run> {
        self.runs.iter_mut().find(|r| r.id == id)
    }

    /// Põe uma execução no começo do diário.
    pub fn push_run(&mut self, run: Run) {
        self.last_run_at = Some(run.at);
        self.runs.insert(0, run);
        self.runs.truncate(MAX_RUNS);
    }

    /// "Lição:" vira lição pendente (uma vez só), "Pedido sugerido:" e "Critério sugerido:" esperam o sim.
    /// Diz se algo mudou.
    pub fn learn(&mut self, text: &str, run_id: Option<&str>, from: &str, now: i64) -> bool {
        let mut changed = false;
        let run_id = run_id.map(str::to_owned);
        for lesson in lessons_of(text) {
            let lesson = redact(&lesson);
            if self.lessons.iter().any(|l| same_lesson(&l.text, &lesson)) {
                continue;
            }
            let new = Lesson {
                id: new_id(),
                text: lesson,
                from: from.into(),
                at: now,
                run_id: run_id.clone(),
                ..Default::default()
            };
            self.lessons.insert(0, new);
            changed = true;
        }
        // Acima do limite saem primeiro as descartadas mais antigas, depois as pendentes; as mantidas por último.
        while self.lessons.len() > MAX_LESSONS {
            let oldest = |status| self.lessons.iter().rposition(|l| l.status == status);
            let at = oldest(LessonStatus::Dropped).or_else(|| oldest(LessonStatus::Pending));
            self.lessons.remove(at.unwrap_or(self.lessons.len() - 1));
        }
        if let Some(text) = suggestion_of(text).filter(|t| *t != self.prompt).map(|t| redact(&t))
            && self.suggestion.as_ref().is_none_or(|s| s.text != text)
        {
            self.suggestion = Some(Suggestion { text, at: now, run_id: run_id.clone() });
            changed = true;
        }
        let items: Vec<String> = criteria_of(text).iter().map(|i| redact(i)).collect();
        if self.criteria.is_empty()
            && !items.is_empty()
            && self.criteria_suggestion.as_ref().is_none_or(|s| s.items != items)
        {
            self.criteria_suggestion = Some(CriteriaSuggestion { items, at: now, run_id });
            changed = true;
        }
        changed
    }

    /// As lições de uma execução que resolveu um problema (precisou corrigir, ou a anterior falhou) valem já.
    fn keep_fixed(&mut self, run_id: &str) {
        let Some(at) = self.runs.iter().position(|r| r.id == run_id) else { return };
        let run = &self.runs[at];
        let after_problem = self.runs.get(at + 1).is_some_and(|r| r.status == RunStatus::Error);
        if run.attempts <= 1 && run.check != Some(CheckResult::Failed) && !after_problem {
            return;
        }
        let pending =
            |l: &&mut Lesson| l.status == LessonStatus::Pending && l.run_id.as_deref() == Some(run_id);
        for lesson in self.lessons.iter_mut().filter(pending) {
            lesson.status = LessonStatus::Kept;
            lesson.from = "fixed".into();
        }
    }

    /// Fecha a execução que estava rodando.
    pub fn finish(&mut self, run_id: &str, end: End, now: i64) {
        if self.run_mut(run_id).is_none_or(|r| r.status != RunStatus::Running) {
            return;
        }
        if !end.reply.is_empty() {
            self.learn(&end.reply, Some(run_id), "run", now);
        }
        let Some(run) = self.run_mut(run_id) else { return };
        run.phase = None;
        run.status = end.outcome.status;
        run.verdict = end.outcome.verdict.or(run.verdict);
        run.check = end.check.or(run.check);
        run.stopped = end.stopped;
        run.ended_at = Some(now);
        run.summary = summary_of(&end.reply);
        run.error = clip_error(&end.outcome.error);
        if end.outcome.status == RunStatus::Ok {
            self.keep_fixed(run_id);
        }
        self.unseen += 1;
        self.reschedule(now);
    }

    /// Uma execução que rodou num lugar, com o VeSTA fechado. O veredito é relido aqui, para as de um executor antigo
    /// contarem igual.
    pub fn import_run(&mut self, rec: PlaceRun, place: &str, now: i64) {
        if self.run_mut(&rec.id).is_some() {
            return;
        }
        let ok = rec.status == RunStatus::Ok;
        let text = rec.text.unwrap_or_default();
        let outcome = match ok {
            true => outcome_of(&text),
            false => End::error(rec.error.unwrap_or_default(), "").outcome,
        };
        let run = Run {
            id: rec.id.clone(),
            at: rec.at,
            ended_at: rec.ended_at,
            trigger: if rec.trigger == "manual" { Trigger::Manual } else { Trigger::Schedule },
            status: outcome.status,
            verdict: outcome.verdict,
            attempts: rec.attempts.filter(|n| *n > 1).unwrap_or_default(),
            check: rec.check,
            summary: summary_of(&rec.summary.unwrap_or_default()),
            error: clip_error(&outcome.error),
            place: Some(place.into()),
            ..Default::default()
        };
        self.last_run_at = self.last_run_at.max(Some(run.at));
        self.runs.push(run);
        self.runs.sort_by_key(|r| std::cmp::Reverse(r.at));
        self.runs.truncate(MAX_RUNS);
        if ok {
            self.learn(&text, Some(&rec.id), "place", now);
            // As lições dos turnos anteriores da correção.
            for lesson in rec.lessons.unwrap_or_default() {
                self.learn(&format!("Lição: {lesson}"), Some(&rec.id), "place", now);
            }
        }
        if outcome.status == RunStatus::Ok {
            self.keep_fixed(&rec.id);
        }
        self.unseen += 1;
    }

    /// Não deu para começar no horário: fica no diário como erro, e a próxima vez segue marcada.
    pub fn fail_start(&mut self, trigger: Trigger, error: &str, now: i64) {
        self.push_run(Run {
            id: new_id(),
            at: now,
            ended_at: Some(now),
            trigger,
            status: RunStatus::Error,
            error: clip_error(error),
            ..Default::default()
        });
        self.unseen += 1;
        self.reschedule(now);
    }

    /// Ao abrir o app: fecha o que ficou rodando. `true`: um horário passou com o app fechado e roda uma vez agora
    /// (o horário continua marcado no passado, e o relógio o pega).
    pub fn recover(&mut self, now: i64) -> bool {
        for run in self.runs.iter_mut().filter(|r| r.status == RunStatus::Running) {
            run.status = RunStatus::Error;
            run.phase = None;
            run.ended_at = Some(now);
            run.error = "O VeSTA fechou durante a execução.".into();
        }
        let missed = self.catch_up && self.wake_at().is_some_and(|at| at <= now);
        if !missed {
            self.reschedule(now);
        }
        missed
    }
}
