//! Perguntas sobre uma equipe: quem é quem, quem tem novidade e quem acorda agora.

use chrono::{Local, TimeZone};

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberState {
    Working,
    /// Esperando a resposta da pessoa.
    Waiting,
    Idle,
    /// Parado pela pessoa.
    Stopped,
}

impl MemberState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Working => "Trabalhando",
            Self::Waiting => "Esperando você",
            Self::Idle => "Parado",
            Self::Stopped => "Parado por você",
        }
    }
}

/// O dia do orçamento, na hora local.
pub fn day_of(at: i64) -> String {
    Local.timestamp_millis_opt(at).single().map(|t| t.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

impl Team {
    pub fn lead(&self) -> Option<&Member> {
        self.members.iter().find(|m| m.lead).or_else(|| self.members.first())
    }

    pub fn member(&self, id: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.id == id)
    }

    pub fn member_mut(&mut self, id: &str) -> Option<&mut Member> {
        self.members.iter_mut().find(|m| m.id == id)
    }

    pub fn name_of<'a>(&'a self, id: &'a str) -> &'a str {
        if id == HUMAN {
            return "Você";
        }
        self.member(id).map_or(id, |m| &m.name)
    }

    /// Quem a IA quis dizer ("Dev", "dev", "Você"...).
    pub fn resolve(&self, who: &str) -> Option<String> {
        let wanted = slug(who);
        if ["voce", "pessoa", "humano"].contains(&wanted.as_str()) {
            return Some(HUMAN.into());
        }
        let found = self.members.iter().find(|m| m.id == who || m.id == wanted || slug(&m.name) == wanted);
        found.map(|m| m.id.clone())
    }

    /// Os fios da mesa: você e o líder, o líder e cada um, e todo par que já conversou.
    pub fn wires(&self) -> Vec<(String, String)> {
        let mut wires: Vec<(String, String)> = Vec::new();
        // Quem já saiu da equipe continua nas mensagens, mas não tem lugar na mesa.
        let here = |id: &str| id == HUMAN || self.member(id).is_some();
        let mut add = |a: &str, b: &str| {
            let known = wires.iter().any(|(x, y)| (x == a && y == b) || (x == b && y == a));
            if a != b && !known && here(a) && here(b) {
                wires.push((a.into(), b.into()));
            }
        };
        let Some(lead) = self.lead() else { return wires };
        add(HUMAN, &lead.id);
        for member in &self.members {
            add(&lead.id, &member.id);
        }
        for message in &self.messages {
            if let (Some(from), Some(to)) = (&message.from, &message.to) {
                add(from, to);
            }
        }
        wires
    }

    pub fn spent_today(&self, now: i64) -> u64 {
        if self.spent.day == day_of(now) { self.spent.tokens } else { 0 }
    }

    pub fn over_budget(&self, now: i64) -> bool {
        self.budget > 0 && self.spent_today(now) >= self.budget
    }

    pub fn busy(&self) -> bool {
        self.members.iter().any(|m| m.busy)
    }

    /// As mensagens que o membro ainda não viu.
    pub fn inbox<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a TeamMessage> {
        let read = self.member(id).map_or(0, |m| m.read_at);
        self.messages.iter().filter(move |m| {
            m.to.as_deref() == Some(id)
                && m.from.as_deref() != Some(id)
                && m.kind != MessageKind::Note
                && m.at > read
        })
    }

    pub fn tasks_of<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Task> {
        self.tasks.iter().filter(move |t| t.assignee == id && t.column != Column::Done)
    }

    /// No que o membro trabalha agora.
    pub fn current_task<'a>(&'a self, id: &'a str) -> Option<&'a Task> {
        let first = |column| self.tasks_of(id).find(|t| t.column == column);
        first(Column::Doing).or_else(|| first(Column::Todo))
    }

    pub fn open_asks(&self) -> impl Iterator<Item = &Ask> {
        self.asks.iter().filter(|a| a.status == AskStatus::Open)
    }

    fn waits_person(&self, id: &str) -> bool {
        self.open_asks().any(|a| a.from == id)
    }

    /// Quem acorda agora: quem está livre e tem novidade, o líder primeiro, sem passar do limite de agents ao mesmo
    /// tempo. Quem perguntou algo à pessoa espera a resposta. `away`: quem está numa VPS que não se alcança agora.
    pub fn due(&self, now: i64, away: &[String]) -> Vec<String> {
        if self.status != TeamStatus::Running || self.over_budget(now) || self.turns >= self.max_turns {
            return Vec::new();
        }
        let busy = self.members.iter().filter(|m| m.busy).count();
        let wants = |m: &&Member| {
            !m.busy
                && !away.contains(&m.id)
                && !self.waits_person(&m.id)
                && (self.inbox(&m.id).next().is_some()
                    || self.tasks_of(&m.id).any(|t| t.column == Column::Todo && t.updated_at > m.read_at))
        };
        let mut members: Vec<&Member> = self.members.iter().collect();
        members.sort_by_key(|m| !m.lead);
        let room = (self.max_parallel as usize).saturating_sub(busy);
        members.into_iter().filter(wants).take(room).map(|m| m.id.clone()).collect()
    }

    pub fn state_of(&self, member: &Member) -> MemberState {
        if self.status == TeamStatus::Stopped {
            MemberState::Stopped
        } else if member.busy {
            MemberState::Working
        } else if self.waits_person(&member.id) {
            MemberState::Waiting
        } else {
            MemberState::Idle
        }
    }
}
