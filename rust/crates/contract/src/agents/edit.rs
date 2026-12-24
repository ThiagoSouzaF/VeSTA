//! O que a pessoa muda num agent: o formulário, as lições e o sim (ou não) às sugestões.

use anyhow::{Context, Result, bail};

use super::{Agent, Lesson, LessonStatus, Schedule, ScheduleKind, same_lesson, schedule::time_of};
use crate::{
    ai::{Mode, Provider},
    new_id,
};

const MAX_NAME: usize = 60;
pub(super) const MAX_PROMPT: usize = 8000;
const MAX_MODEL: usize = 120;
const MAX_SKILLS: usize = 8;
const MAX_LESSON: usize = 240;
const MAX_CRITERIA: usize = 8;
const MAX_CRITERION: usize = 200;
const INTERVALS: [u32; 7] = [1, 2, 3, 4, 6, 8, 12];

pub(super) fn manual() -> Schedule {
    Schedule { kind: ScheduleKind::Manual, time: "08:30".into(), days: Vec::new(), hours: 4 }
}

fn clean(text: &str, max: usize) -> String {
    text.trim().chars().take(max).collect()
}

/// Um item por linha, sem marcador de lista, cada um uma vez.
pub(super) fn normalize_criteria(lines: Vec<String>) -> Vec<String> {
    let mut items: Vec<String> = Vec::new();
    for line in lines.iter().flat_map(|l| l.lines()) {
        let line = line.trim();
        let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let numbered = (digits > 0).then(|| line[digits..].strip_prefix(['.', ')'])).flatten();
        let item = line.strip_prefix(['-', '*', '•']).or(numbered).map_or(line, str::trim_start);
        let item = clean(item, MAX_CRITERION);
        if !item.is_empty() && !items.contains(&item) {
            items.push(item);
        }
    }
    items.truncate(MAX_CRITERIA);
    items
}

/// Uma agenda que veio da tela, com o que não faz sentido trocado pelo padrão.
pub fn normalize_schedule(mut s: Schedule) -> Result<Schedule> {
    if time_of(&s.time).is_none() {
        s.time = manual().time;
    }
    s.days.retain(|d| *d <= 6);
    s.days.sort_unstable();
    s.days.dedup();
    if !INTERVALS.contains(&s.hours) {
        s.hours = 4;
    }
    if s.kind != ScheduleKind::Weekly {
        s.days.clear();
    } else if s.days.is_empty() {
        bail!("Escolha ao menos um dia da semana");
    }
    Ok(s)
}

/// Os campos do formulário do agent.
#[derive(Clone, Debug)]
pub struct AgentInput {
    pub name: String,
    pub prompt: String,
    pub provider: Provider,
    pub model: String,
    pub project_id: Option<String>,
    pub mode: Mode,
    pub memory: bool,
    pub skills: bool,
    pub skill_names: Vec<String>,
    pub schedule: Schedule,
    pub enabled: bool,
    pub catch_up: bool,
    pub criteria: Vec<String>,
    pub check: bool,
}

impl From<&Agent> for AgentInput {
    fn from(a: &Agent) -> Self {
        let a = a.clone();
        Self {
            name: a.name,
            prompt: a.prompt,
            provider: a.provider,
            model: a.model,
            project_id: a.project_id,
            mode: a.mode,
            memory: a.memory,
            skills: a.skills,
            skill_names: a.skill_names,
            schedule: a.schedule,
            enabled: a.enabled,
            catch_up: a.catch_up,
            criteria: a.criteria,
            check: a.check,
        }
    }
}

impl Default for AgentInput {
    fn default() -> Self {
        Self::from(&Agent::default())
    }
}

/// O que a pessoa diz sobre uma lição.
#[derive(Clone, Debug)]
pub enum LessonAction {
    /// Uma lição escrita por ela, que vale já.
    Add(String),
    Keep(String),
    Drop(String),
}

impl Agent {
    /// Confere o que veio do formulário e aplica; o diário e as datas ficam.
    pub fn apply(&mut self, input: AgentInput, now: i64) -> Result<()> {
        let name = clean(&input.name, MAX_NAME);
        if name.is_empty() {
            bail!("Dê um nome ao agent");
        }
        let prompt = clean(&input.prompt, MAX_PROMPT);
        if prompt.is_empty() {
            bail!("Escreva o que o agent deve fazer");
        }
        let mut skill_names: Vec<String> = Vec::new();
        for skill in input.skill_names.iter().map(|s| clean(s, 80)) {
            if !skill.is_empty() && !skill_names.contains(&skill) {
                skill_names.push(skill);
            }
        }
        skill_names.truncate(MAX_SKILLS);
        self.schedule = normalize_schedule(input.schedule)?;
        // Editada à mão, a tarefa anterior também pode voltar.
        if !self.prompt.is_empty() && self.prompt != prompt {
            self.keep_version("Editado à mão", now);
        }
        self.name = name;
        self.prompt = prompt;
        self.provider = input.provider;
        self.model = clean(&input.model, MAX_MODEL);
        self.project_id = input.project_id.filter(|p| !p.is_empty());
        self.mode = input.mode;
        self.memory = input.memory;
        self.skills = input.skills;
        self.skill_names = skill_names;
        self.enabled = input.enabled;
        self.catch_up = input.catch_up;
        self.criteria = normalize_criteria(input.criteria);
        self.check = input.check;
        self.updated_at = now;
        self.reschedule(now);
        Ok(())
    }

    /// Uma lição descartada fica escondida, para o agent não propor de novo; a pessoa ainda pode escrevê-la.
    pub fn edit_lesson(&mut self, action: LessonAction, now: i64) -> Result<()> {
        let (id, status) = match action {
            LessonAction::Add(text) => {
                let text = clean(&text.split_whitespace().collect::<Vec<_>>().join(" "), MAX_LESSON);
                if text.is_empty() {
                    bail!("Escreva a lição");
                }
                let same = self.lessons.iter().position(|l| same_lesson(&l.text, &text));
                if let Some(at) = same {
                    if self.lessons[at].status != LessonStatus::Dropped {
                        bail!("O agent já tem esta lição");
                    }
                    self.lessons.remove(at);
                }
                let lesson = Lesson {
                    id: new_id(),
                    text,
                    status: LessonStatus::Kept,
                    from: "person".into(),
                    at: now,
                    ..Default::default()
                };
                self.lessons.insert(0, lesson);
                return Ok(());
            }
            LessonAction::Keep(id) => (id, LessonStatus::Kept),
            LessonAction::Drop(id) => (id, LessonStatus::Dropped),
        };
        let lesson = self.lessons.iter_mut().find(|l| l.id == id).context("Lição não encontrada")?;
        lesson.status = status;
        if status == LessonStatus::Dropped {
            lesson.at = now;
        }
        Ok(())
    }

    /// O pedido sugerido só troca o atual com o sim; nos dois casos a sugestão sai.
    pub fn answer_suggestion(&mut self, accept: bool, now: i64) {
        if let Some(suggestion) = self.suggestion.take()
            && accept
        {
            self.keep_version("Antes do pedido sugerido", now);
            self.prompt = clean(&suggestion.text, MAX_PROMPT);
            self.updated_at = now;
        }
    }

    pub fn answer_criteria(&mut self, accept: bool, now: i64) {
        if let Some(suggestion) = self.criteria_suggestion.take()
            && accept
        {
            self.criteria = normalize_criteria(suggestion.items);
            self.updated_at = now;
        }
    }
}
