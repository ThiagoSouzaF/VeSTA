//! A memória compartilhada (AI Memory). O serviço de chat fala com ela só por estes pedidos:
//! [`MemoryContext`] e [`MemoryEndpoint`] antes da resposta, [`MemoryTurnStarted`] e [`MemoryTurnEnded`] em volta
//! dela, [`MemoryHandoff`] ao trocar de IA ou de projeto e [`ForgetChatMemory`] ao apagar um chat.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::{Extra, ai::Provider, chat::Message, request};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteKind {
    /// Vale para todos os projetos.
    Preference,
    /// Resumo de uma conversa.
    Session,
    /// Regra, armadilha, decisão ou conceito que saiu da consolidação.
    Insight,
    /// O que a pessoa escreveu.
    #[default]
    #[serde(other)]
    Note,
}

/// Uma página da memória que o VeSTA conhece.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Note {
    pub id: String,
    pub path: String,
    pub kind: NoteKind,
    pub project_id: Option<String>,
    pub chat_id: Option<String>,
    pub title: String,
    pub body: String,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Uma preferência do perfil (como a pessoa trabalha), comum a todos os projetos.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProfileEntry {
    pub path: String,
    pub category: String,
    pub statement: String,
    pub applies_to: Vec<String>,
    pub origin: Option<Origin>,
}

/// De onde veio uma preferência.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Origin {
    pub provider: String,
    pub chat_title: String,
    pub at: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub connected: bool,
    pub error: Option<String>,
    pub dir: String,
    /// O endereço MCP, quando o servidor está de pé.
    pub endpoint: Option<String>,
    /// Eventos na fila em disco, esperando o servidor.
    pub spool_pending: usize,
    /// Conversas com um trecho aberto no servidor.
    pub open_sessions: usize,
    pub session_error: Option<String>,
}

/// O que vai antes da mensagem da pessoa.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recall {
    /// Vazio: nada a acrescentar.
    pub text: String,
    /// Para a atividade "Memória compartilhada consultada" da resposta.
    pub detail: String,
}

/// O servidor MCP que as IAs usam para consultar e gravar (workspace `vesta`, projeto do chat ou `inbox`).
#[derive(Clone, Debug, PartialEq)]
pub struct Endpoint {
    pub url: String,
    pub token: String,
}

/// Quem conta à memória o que aconteceu numa conversa do VeSTA. As IAs levam este nome em `AI_MEMORY_CAPTURE_OWNER`, e a
/// captura própria delas não registra o turno de novo.
pub const PRODUCER: &str = "vesta.desktop";

/// Quem a conversa deixou para trás.
#[derive(Clone, Debug)]
pub enum HandoffFrom {
    Provider(Provider),
    /// O nome do projeto anterior; `None` é o Espaço pessoal.
    Project(Option<String>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScheduleKind {
    #[default]
    Manual,
    Daily,
    Weekdays,
    Weekly,
    Interval,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Schedule {
    pub kind: ScheduleKind,
    /// `HH:MM`, hora local.
    pub time: String,
    /// 0 é domingo.
    pub days: Vec<u8>,
    /// De quantas em quantas horas, no modo intervalo.
    pub hours: u32,
}

impl Default for Schedule {
    fn default() -> Self {
        Self { kind: ScheduleKind::Daily, time: "03:00".into(), days: Vec::new(), hours: 4 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunStatus {
    Running,
    Ok,
    #[default]
    Error,
}

/// Uma execução da consolidação.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Run {
    pub id: String,
    pub at: i64,
    pub ended_at: Option<i64>,
    /// `manual` ou `schedule`.
    pub trigger: String,
    pub provider: Provider,
    pub status: RunStatus,
    pub stretches: usize,
    /// Memórias enviadas para revisão.
    pub reviewed: usize,
    pub pages: usize,
    pub removed: usize,
    pub error: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Consolidation {
    pub provider: Provider,
    pub model: String,
    pub schedule: Schedule,
    pub next_run_at: Option<i64>,
    /// Da mais nova para a mais antiga.
    pub runs: Vec<Run>,
    /// Projeto ("" é o Espaço pessoal) -> quando as memórias dele foram revisadas pela última vez.
    pub compacted_at: std::collections::BTreeMap<String, i64>,
    /// Trechos de conversa esperando; calculado na leitura.
    #[serde(skip)]
    pub waiting: usize,
}

pub struct MemoryStatus;
/// `project: None` traz tudo; `Some(None)` só o Espaço pessoal. As mais novas primeiro.
#[derive(Default)]
pub struct Notes {
    pub project: Option<Option<String>>,
}
pub struct ReadNote(pub String);
/// Busca no servidor; a resposta é o texto dele (JSON).
pub struct SearchMemory {
    pub query: String,
    pub project: Option<String>,
}
/// Sem `id` cria uma nota ou preferência; com `id` muda título e texto.
#[derive(Default)]
pub struct SaveNote {
    pub id: Option<String>,
    pub kind: NoteKind,
    pub project: Option<String>,
    pub title: String,
    pub body: String,
}
pub struct DeleteNote(pub String);

pub struct Profile;
/// Com `path` substitui a entrada; sem ele o caminho sai da categoria e do assunto.
#[derive(Default)]
pub struct SaveProfile {
    pub path: Option<String>,
    pub category: String,
    pub subject: String,
    pub statement: String,
}
pub struct DeleteProfile(pub String);

/// `fresh`: a IA começa sem sessão nativa (primeira mensagem, passagem de bastão, Drael) e recebe o perfil e o resumo
/// do projeto; depois só as notas novas ligadas à mensagem. Vazio com a memória desligada; erro se o servidor falhar.
pub struct MemoryContext {
    pub chat: String,
    pub prompt: String,
    pub fresh: bool,
}
/// `None` quando a memória (ou as ferramentas dela) está desligada para o chat.
pub struct MemoryEndpoint {
    pub chat: String,
}
/// Responde na hora: o envio ao servidor acontece em segundo plano, na ordem dos pedidos.
pub struct MemoryTurnStarted {
    pub chat: String,
    pub text: String,
}
pub struct MemoryTurnEnded {
    pub chat: String,
    pub reply: Arc<Message>,
}
/// Peça depois de gravar a nova IA ou o novo projeto no chat.
pub struct MemoryHandoff {
    pub chat: String,
    pub from: HandoffFrom,
}
/// O chat foi apagado: nada dele é consolidado.
pub struct ForgetChatMemory {
    pub chat: String,
}

pub struct GetConsolidation;
/// Só os campos preenchidos mudam.
#[derive(Default)]
pub struct SetConsolidation {
    pub provider: Option<Provider>,
    pub model: Option<String>,
    pub schedule: Option<Schedule>,
}
/// Começa agora e responde com o id da execução; o andamento chega por `Event::Changed`.
pub struct RunConsolidation;

request! {
    MemoryStatus => Status;
    Notes => Vec<Note>;
    ReadNote => Note;
    SearchMemory => String;
    SaveNote => Note;
    DeleteNote => ();
    Profile => Vec<ProfileEntry>;
    SaveProfile => Vec<ProfileEntry>;
    DeleteProfile => ();
    MemoryContext => Recall;
    MemoryEndpoint => Option<Endpoint>;
    MemoryTurnStarted => ();
    MemoryTurnEnded => ();
    MemoryHandoff => ();
    ForgetChatMemory => ();
    GetConsolidation => Consolidation;
    SetConsolidation => Consolidation;
    RunConsolidation => String;
}
