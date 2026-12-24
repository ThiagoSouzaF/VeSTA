//! O que o formulário manda e como vira uma equipe válida.

use anyhow::{Result, bail};

use crate::ai::{Mode, Provider};

use super::*;

/// O contexto e a "alma" são textos longos: um SOUL.md cabe.
const MAX_LONG: usize = 8000;

#[derive(Clone, Debug)]
pub struct MemberInput {
    /// Vazio num membro novo: sai do nome.
    pub id: String,
    pub name: String,
    pub role: String,
    pub soul: String,
    pub provider: Provider,
    pub model: String,
    pub mode: Mode,
    pub lead: bool,
    pub place: String,
}

impl Default for MemberInput {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            role: String::new(),
            soul: String::new(),
            provider: Provider::Claude,
            model: String::new(),
            mode: Mode::Edit,
            lead: false,
            place: HERE.into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct TeamInput {
    pub name: String,
    pub project_id: String,
    pub goal: String,
    pub context: String,
    pub members: Vec<MemberInput>,
    pub max_parallel: u32,
    pub budget: u64,
    pub max_turns: u32,
    pub memory: bool,
}

impl Default for TeamInput {
    fn default() -> Self {
        Self {
            name: String::new(),
            project_id: String::new(),
            goal: String::new(),
            context: String::new(),
            members: Vec::new(),
            max_parallel: 2,
            budget: DEFAULT_BUDGET,
            max_turns: DEFAULT_TURNS,
            memory: true,
        }
    }
}

/// Uma equipe pronta, de onde o formulário começa.
pub struct TeamTemplate {
    pub id: &'static str,
    pub label: &'static str,
    pub members: Vec<MemberInput>,
}

pub fn templates() -> Vec<TeamTemplate> {
    let member = |name: &str, role: &str, provider, mode| MemberInput {
        name: name.into(),
        role: role.into(),
        provider,
        mode,
        lead: name == "Líder",
        ..Default::default()
    };
    let lead = || member("Líder", "planeja, distribui e junta o trabalho", Provider::Claude, Mode::Read);
    let dev = || member("Dev", "implementa as tarefas", Provider::Codex, Mode::Edit);
    let review = || member("Revisor", "revisa o código e devolve com o motivo", Provider::Claude, Mode::Read);
    let tests = member("Testes", "escreve e roda os testes", Provider::OpenCode, Mode::Edit);
    let docs = member("Docs", "atualiza o README e a documentação", Provider::Drael, Mode::Edit);
    vec![
        TeamTemplate { id: "trio", label: "Líder, Dev e Revisor", members: vec![lead(), dev(), review()] },
        TeamTemplate {
            id: "squad",
            label: "Líder, Dev, Testes, Revisor e Docs",
            members: vec![lead(), dev(), tests, review(), docs],
        },
    ]
}

/// Numa linha só, até `max` caracteres.
pub(crate) fn clip(text: &str, max: usize) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

/// Mantém as quebras de linha.
fn clip_long(text: &str, max: usize) -> String {
    text.replace("\r\n", "\n").trim().chars().take(max).collect()
}

/// Nome sem acentos nem espaços, para ids e nomes de branch.
pub fn slug(text: &str) -> String {
    let plain = |c: char| match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        c if c.is_ascii_alphanumeric() => c,
        _ => ' ',
    };
    let ascii: String = text.to_lowercase().chars().map(plain).collect();
    let slug: String = ascii.split_whitespace().collect::<Vec<_>>().join("-").chars().take(30).collect();
    if slug.is_empty() { "membro".into() } else { slug }
}

/// Onde os cartões começam: o líder no meio e os outros num arco.
fn layout(members: &mut [Member]) {
    if members.iter().all(|m| m.x.is_some() && m.y.is_some()) {
        return;
    }
    let others = members.iter().filter(|m| !m.lead).count();
    let mut i = 0;
    for member in members {
        let point = if member.lead {
            Point { x: 0.5, y: 0.44 }
        } else {
            let t = if others == 1 { 0.5 } else { i as f64 / (others - 1) as f64 };
            i += 1;
            let angle = std::f64::consts::PI * (0.92 - 0.84 * t);
            Point { x: 0.5 + angle.cos() * 0.36, y: 0.56 + angle.sin() * 0.28 }
        };
        if member.x.is_none() || member.y.is_none() {
            (member.x, member.y) = (Some(point.x), Some(point.y));
        }
    }
}

/// Os membros do formulário, mantendo o que cada um já fez.
fn members(input: Vec<MemberInput>, past: &[Member]) -> Result<Vec<Member>> {
    let mut members: Vec<Member> = Vec::new();
    for (i, m) in input.into_iter().take(MAX_MEMBERS).enumerate() {
        let number = i + 1;
        let mut name = clip(&m.name, 30);
        if name.is_empty() {
            name = format!("Agent {number}");
        }
        let taken = |id: &str| id == HUMAN || members.iter().any(|x| x.id == id);
        let mut id: String = m.id.chars().take(40).collect();
        if id.is_empty() || taken(&id) {
            id = slug(&name);
        }
        while taken(&id) {
            id = format!("{id}-{number}");
        }
        if members.iter().any(|x| x.name.to_lowercase() == name.to_lowercase()) {
            bail!("Cada agent da equipe precisa de um nome diferente");
        }
        let old = past.iter().find(|x| x.id == id).cloned().unwrap_or_default();
        let role = clip(&m.role, 120);
        let safe = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        let place = !m.place.is_empty() && m.place.len() <= 40 && m.place.chars().all(safe);
        members.push(Member {
            id,
            name,
            role: if role.is_empty() { "ajuda a equipe".into() } else { role },
            soul: clip_long(&m.soul, MAX_LONG),
            provider: m.provider,
            model: clip(&m.model, 80),
            // Ninguém fica olhando o chat de um agent para aprovar cada passo.
            mode: if m.mode == Mode::Read { Mode::Read } else { Mode::Edit },
            lead: m.lead,
            place: if place { m.place } else { HERE.into() },
            ..old
        });
    }
    if members.len() < 2 {
        bail!("Uma equipe precisa de pelo menos dois agents");
    }
    if members.iter().filter(|m| m.lead).count() != 1 {
        let lead = members.iter().position(|m| m.lead).unwrap_or(0);
        members.iter_mut().enumerate().for_each(|(i, m)| m.lead = i == lead);
    }
    layout(&mut members);
    Ok(members)
}

impl Team {
    /// Aplica o formulário. O que a equipe fez (quadro, mensagens, campos desconhecidos) fica.
    pub fn apply(&mut self, input: TeamInput) -> Result<()> {
        let name = clip(&input.name, 60);
        if name.is_empty() {
            bail!("Dê um nome para a equipe");
        }
        if input.project_id.is_empty() {
            bail!("Escolha o projeto em que a equipe trabalha");
        }
        let goal = clip_long(&input.goal, 4000);
        if goal.is_empty() {
            bail!("Escreva o objetivo da equipe");
        }
        self.members = members(input.members, &self.members)?;
        self.name = name;
        self.project_id = input.project_id;
        self.goal = goal;
        self.context = clip_long(&input.context, MAX_LONG);
        self.max_parallel = if (1..=4).contains(&input.max_parallel) { input.max_parallel } else { 2 };
        self.budget = input.budget;
        self.max_turns = input.max_turns.clamp(4, 200);
        self.memory = input.memory;
        self.settle_absent();
        Ok(())
    }

    /// Quem saiu não espera mais resposta, e o que ele não terminou fica com o líder.
    fn settle_absent(&mut self) {
        let Some(lead) = self.lead().map(|m| m.id.clone()) else { return };
        let here: Vec<String> = self.members.iter().map(|m| m.id.clone()).collect();
        self.asks.retain(|a| a.status != AskStatus::Open || here.contains(&a.from));
        for task in self.tasks.iter_mut().filter(|t| t.column != Column::Done) {
            if !here.contains(&task.assignee) {
                task.assignee = lead.clone();
            }
            task.reviewer.take_if(|id| !here.contains(id));
        }
    }

    /// O formulário de uma equipe que já existe.
    pub fn input(&self) -> TeamInput {
        let member = |m: &Member| MemberInput {
            id: m.id.clone(),
            name: m.name.clone(),
            role: m.role.clone(),
            soul: m.soul.clone(),
            provider: m.provider,
            model: m.model.clone(),
            mode: m.mode,
            lead: m.lead,
            place: m.place.clone(),
        };
        TeamInput {
            name: self.name.clone(),
            project_id: self.project_id.clone(),
            goal: self.goal.clone(),
            context: self.context.clone(),
            members: self.members.iter().map(member).collect(),
            max_parallel: self.max_parallel,
            budget: self.budget,
            max_turns: self.max_turns,
            memory: self.memory,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_leaves_hands_the_work_to_the_lead() {
        let form = |members| TeamInput {
            name: "Time".into(),
            project_id: "p".into(),
            goal: "Site".into(),
            members,
            ..Default::default()
        };
        let mut team = Team::default();
        team.apply(form(templates().swap_remove(0).members)).unwrap();
        let task = |column| Task { assignee: "dev".into(), column, ..Default::default() };
        team.tasks = vec![task(Column::Doing), task(Column::Done)];
        team.asks = vec![Ask { from: "dev".into(), ..Default::default() }];
        let message =
            |to: &str| TeamMessage { from: Some("dev".into()), to: Some(to.into()), ..Default::default() };
        team.messages = vec![message("revisor")];
        assert_eq!(team.wires().len(), 4);

        let mut input = team.input();
        input.members.retain(|m| m.id != "dev");
        team.apply(input).unwrap();
        assert_eq!((team.tasks[0].assignee.as_str(), team.tasks[1].assignee.as_str()), ("lider", "dev"));
        assert!(team.asks.is_empty());
        assert_eq!(team.wires().len(), 2);
    }
}
