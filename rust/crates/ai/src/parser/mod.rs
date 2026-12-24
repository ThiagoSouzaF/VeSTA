//! O que cada CLI escreve -> os eventos internos do VeSTA. Puro (JSON entra, eventos saem), testável sem processo.

mod claude;
mod codex;
pub(crate) mod display;
mod drael;
mod opencode;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};

use serde_json::Value;
use vesta_contract::{
    ai::Provider,
    chat::TaskStatus,
    usage::{Tokens, Window},
};

use crate::session::BackgroundTask;
use display::{clip, str_of};

#[derive(Debug)]
pub(crate) enum Event {
    Session(String),
    Text(String),
    Activity(ActivityPatch),
    Subagent(Box<SubagentPatch>),
    Cost(Tokens),
    RateLimit { windows: Vec<Window>, plan: Option<String> },
    Tasks(Vec<BackgroundTask>),
    Error(String),
}

/// Só os campos preenchidos mudam a atividade já conhecida.
#[derive(Debug, Default)]
pub(crate) struct ActivityPatch {
    pub id: Option<String>,
    pub kind: Option<String>,
    pub label: Option<String>,
    pub title: Option<String>,
    pub detail: Option<String>,
    pub result: Option<String>,
    pub status: Option<TaskStatus>,
    pub background: bool,
    pub task_id: Option<String>,
    pub ended_at: Option<i64>,
}

#[derive(Debug, Default)]
pub(crate) struct SubagentPatch {
    pub id: String,
    pub label: Option<String>,
    pub subagent_type: Option<String>,
    pub prompt: Option<String>,
    pub result: Option<String>,
    pub status: Option<TaskStatus>,
    pub background: bool,
    pub task_id: Option<String>,
    pub ended_at: Option<i64>,
    pub stats: Option<Value>,
    pub step: Option<ActivityPatch>,
}

/// O que todos os provedores compartilham.
#[derive(Default)]
pub(crate) struct Core {
    pub text: String,
    /// Claude: uma mensagem nova depois de uma tarefa começa um parágrafo. Codex: o mesmo entre mensagens.
    pub gap: bool,
    pub paragraph: bool,
    /// Codex: a conversa do chat e as dos subagentes (-> cartão e nome).
    pub main_thread: Option<String>,
    pub thread_owner: HashMap<String, String>,
    pub thread_label: HashMap<String, String>,
    pub subs: HashSet<String>,
    pub sub_labels: HashMap<String, String>,
    /// Claude: tool_use -> cartão do subagente, para o pedido de permissão dizer quem pergunta.
    pub tool_owner: HashMap<String, String>,
    pub background: HashSet<String>,
    /// Claude: tarefas em segundo plano que a CLI ainda acompanha, com o tipo de cada uma.
    pub tasks: Vec<(String, BackgroundTask)>,
    pub out: Vec<Event>,
}

impl Core {
    pub fn append(&mut self, text: &str) {
        if !text.is_empty() {
            self.text.push_str(text);
            self.out.push(Event::Text(text.into()));
        }
    }

    pub fn activity(&mut self, mut patch: ActivityPatch) {
        patch.detail = patch.detail.map(|d| clip(&d, 3000));
        self.out.push(Event::Activity(patch));
    }

    pub fn subagent(&mut self, patch: SubagentPatch) {
        self.out.push(Event::Subagent(Box::new(patch)));
    }

    /// `input` é o que a ferramenta de subagente recebeu: description, prompt e subagent_type.
    pub fn start_sub(&mut self, id: &str, input: &Value, status: TaskStatus, result: Option<String>) {
        let description = str_of(&input["description"]);
        let prompt = str_of(&input["prompt"]);
        let kind =
            [&input["subagent_type"], &input["subagentType"]].into_iter().map(str_of).find(|s| !s.is_empty());
        let title =
            if description.is_empty() { prompt.split('\n').next().unwrap_or("") } else { description };
        let short = if title.is_empty() { kind.unwrap_or("subagente") } else { title };
        self.subs.insert(id.into());
        self.sub_labels.insert(id.into(), clip(short, 120));
        self.subagent(SubagentPatch {
            id: id.into(),
            subagent_type: Some(clip(kind.unwrap_or("agent"), 80)),
            label: Some(clip(title, 200)),
            prompt: Some(clip(prompt, 6000)),
            status: Some(status),
            result,
            ..Default::default()
        });
    }

    /// Comandos e monitores (os subagentes não contam): o motivo para continuar acompanhando um chat.
    pub fn follow_tasks(&self) -> Vec<BackgroundTask> {
        self.tasks.iter().filter(|(kind, _)| kind != "local_agent").map(|(_, t)| t.clone()).collect()
    }
}

enum Kind {
    Claude(claude::State),
    Codex(codex::State),
    OpenCode(opencode::State),
    Drael(drael::State),
}

pub(crate) struct Parser {
    pub core: Core,
    kind: Kind,
}

impl Parser {
    pub fn new(provider: Provider) -> Self {
        let kind = match provider {
            Provider::Claude => Kind::Claude(Default::default()),
            Provider::Codex => Kind::Codex(Default::default()),
            Provider::OpenCode => Kind::OpenCode(Default::default()),
            Provider::Drael => Kind::Drael(Default::default()),
        };
        Self { core: Core::default(), kind }
    }

    pub fn accept(&mut self, event: &Value) -> Vec<Event> {
        match &mut self.kind {
            Kind::Claude(state) => state.accept(&mut self.core, event),
            Kind::Codex(state) => state.accept(&mut self.core, event),
            Kind::OpenCode(state) => state.accept(&mut self.core, event),
            Kind::Drael(state) => state.accept(&mut self.core, event),
        }
        std::mem::take(&mut self.core.out)
    }

    /// Um novo turno no mesmo processo: o texto recomeça.
    pub fn next_turn(&mut self) {
        self.core.text.clear();
        self.core.gap = false;
        self.core.paragraph = false;
    }

    /// Subagentes em segundo plano ainda trabalhando: quando terminam, outro turno começa no mesmo processo.
    pub fn background_running(&self) -> bool {
        !self.core.background.is_empty()
    }

    /// Nome do subagente dono da ferramenta, se for de um.
    pub fn owner_of(&self, tool_use: &str) -> Option<String> {
        let id = self.core.tool_owner.get(tool_use)?;
        Some(self.core.sub_labels.get(id).cloned().unwrap_or_else(|| "subagente".into()))
    }

    pub fn owner_of_thread(&self, thread: &str) -> Option<String> {
        if thread.is_empty() || self.core.main_thread.as_deref() == Some(thread) {
            return None;
        }
        let label = self.core.thread_label.get(thread);
        let label = label.or_else(|| self.core.sub_labels.get(self.core.thread_owner.get(thread)?));
        Some(label.cloned().unwrap_or_else(|| "subagente".into()))
    }
}
