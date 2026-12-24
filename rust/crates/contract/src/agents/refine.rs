//! O que o refino muda num agent: a proposta espera, e toda troca guarda a tarefa e as lições que havia.

use anyhow::{Context, Result};

use super::{Agent, Lesson, LessonStatus, edit::MAX_PROMPT, same_lesson};
use crate::{
    new_id,
    refine::{AgentProposal, MAX_VERSIONS, Version, clean_note},
};

impl Agent {
    pub fn kept_lessons(&self) -> Vec<String> {
        self.lessons_with(LessonStatus::Kept).map(|l| l.text.clone()).collect()
    }

    /// Guarda o que o agent é agora como a versão mais nova.
    pub fn keep_version(&mut self, note: &str, now: i64) {
        let version = Version {
            n: self.versions.iter().map(|v| v.n).max().unwrap_or(0) + 1,
            at: now,
            note: clean_note(note),
            prompt: Some(self.prompt.clone()),
            lessons: self.kept_lessons(),
            ..Default::default()
        };
        self.versions.insert(0, version);
        self.versions.truncate(MAX_VERSIONS);
    }

    fn set_kept(&mut self, texts: &[String], now: i64) {
        self.lessons
            .retain(|l| l.status != LessonStatus::Kept && !texts.iter().any(|t| same_lesson(t, &l.text)));
        let kept = texts.iter().map(|text| Lesson {
            id: new_id(),
            text: text.clone(),
            status: LessonStatus::Kept,
            from: "refine".into(),
            at: now,
            ..Default::default()
        });
        self.lessons.splice(0..0, kept);
        self.lessons.truncate(super::MAX_LESSONS);
    }

    fn set_prompt(&mut self, prompt: &str, now: i64) {
        self.prompt = prompt.trim().chars().take(MAX_PROMPT).collect();
        self.updated_at = now;
    }

    pub fn apply_proposal(&mut self, now: i64) -> Result<()> {
        let proposal: AgentProposal = self.proposal.take().context("Não há proposta esperando")?;
        let why = proposal.meta.changes.first().map_or("proposta da IA", String::as_str);
        self.keep_version(&format!("Antes do refino: {why}"), now);
        self.set_prompt(&proposal.prompt, now);
        if let Some(lessons) = &proposal.lessons {
            self.set_kept(lessons, now);
        }
        self.reviewed_at = now;
        Ok(())
    }

    pub fn restore_version(&mut self, n: u64, now: i64) -> Result<()> {
        let version = self.versions.iter().find(|v| v.n == n).context("Versão não encontrada")?.clone();
        self.keep_version(&format!("Antes de voltar à versão {n}"), now);
        self.set_prompt(version.prompt.as_deref().unwrap_or(&self.prompt.clone()), now);
        self.set_kept(&version.lessons, now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::refine::ProposalMeta;

    #[test]
    fn applying_and_coming_back_keep_what_there_was() {
        let kept = Lesson { text: "velha".into(), status: LessonStatus::Kept, ..Default::default() };
        let mut agent = Agent { prompt: "antiga".into(), lessons: vec![kept], ..Default::default() };
        assert!(agent.apply_proposal(1).is_err());
        agent.proposal = Some(AgentProposal {
            prompt: "nova".into(),
            lessons: Some(vec!["junta".into()]),
            meta: ProposalMeta { changes: vec!["juntou".into()], ..Default::default() },
        });
        agent.apply_proposal(2).unwrap();
        assert_eq!((agent.prompt.as_str(), agent.kept_lessons()), ("nova", vec!["junta".to_owned()]));
        assert_eq!((agent.reviewed_at, agent.versions[0].note.as_str()), (2, "Antes do refino: juntou"));
        agent.restore_version(1, 3).unwrap();
        assert_eq!((agent.prompt.as_str(), agent.kept_lessons()), ("antiga", vec!["velha".to_owned()]));
        assert_eq!((agent.versions.len(), agent.versions[0].n), (2, 2));
    }
}
