use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::{
    Extra,
    ai::{Effort, Mode, Provider},
    attachments::Attachment,
    request,
    usage::Tokens,
};

/// Um chat sem as mensagens: é o que as listas mostram e o que fica na memória.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatHead {
    pub id: String,
    pub title: String,
    pub provider: Provider,
    pub model: String,
    pub agent: String,
    pub project_id: Option<String>,
    pub mode: Mode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    /// A sessão nativa da IA, para continuar de onde parou.
    pub session_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub memory: bool,
    /// "Sempre neste chat": o que a pessoa já liberou.
    pub permission_rules: Vec<String>,
    /// Outra IA (ou outra pasta) vai continuar: a próxima mensagem leva o histórico.
    pub handoff_pending: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handoff_reason: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for ChatHead {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: "Novo chat".into(),
            provider: Provider::Claude,
            model: String::new(),
            agent: String::new(),
            project_id: None,
            mode: Mode::Edit,
            effort: None,
            session_id: None,
            created_at: 0,
            updated_at: 0,
            memory: true,
            permission_rules: Vec::new(),
            handoff_pending: false,
            handoff_reason: None,
            extra: Extra::new(),
        }
    }
}

impl Message {
    /// Os arquivos que a pessoa mandou com a mensagem.
    pub fn attachments(&self) -> Vec<Attachment> {
        let list = self.extra.get("attachments").cloned().unwrap_or_default();
        serde_json::from_value(list).unwrap_or_default()
    }
}

impl ChatHead {
    /// Conversas de quests, agents, equipes e refino pertencem às suas telas, não à lista de conversas.
    pub fn is_listed(&self) -> bool {
        !["questId", "agentId", "teamId", "refine", "hidden", "confine"]
            .iter()
            .any(|key| self.extra.get(*key).is_some_and(|v| !v.is_null() && v != false))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    #[default]
    User,
    Assistant,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TurnStatus {
    Running,
    #[default]
    Done,
    Cancelled,
    Error,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatus {
    Running,
    #[default]
    Done,
    Error,
    Stopped,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Message {
    pub id: String,
    pub role: Role,
    pub text: String,
    pub created_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    pub status: TurnStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<Provider>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub activities: Vec<Activity>,
    /// Atividades antigas que saíram da lista para a resposta não crescer sem fim.
    #[serde(skip_serializing_if = "is_zero")]
    pub activities_dropped: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub subagents: Vec<Subagent>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<Permission>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<Tokens>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Algo que a IA fez: um comando, uma edição, uma busca...
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Activity {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// `command`, `file`, `search`, `web`, `mcp`, `monitor`; vazio é uma ferramenta qualquer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    pub status: TaskStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub background: bool,
    /// Continua rodando no computador, mas ninguém mais acompanha.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub detached: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Subagent {
    pub tool_use_id: String,
    pub label: String,
    pub subagent_type: String,
    pub prompt: String,
    pub result: String,
    pub status: TaskStatus,
    pub started_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub background: bool,
    pub steps: Vec<Activity>,
    #[serde(skip_serializing_if = "is_zero")]
    pub steps_dropped: u32,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PermissionStatus {
    Pending,
    Allowed,
    Always,
    /// Liberada por uma regra que a pessoa já tinha criado.
    Auto,
    Denied,
    #[default]
    Cancelled,
    Expired,
}

/// Um pedido da IA que espera (ou já teve) a resposta da pessoa.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Permission {
    pub id: String,
    pub chat_id: String,
    pub provider: Provider,
    pub tool: String,
    pub title: String,
    pub command: String,
    pub detail: String,
    pub subagent: String,
    /// O que "sempre neste chat" vai liberar, por extenso.
    pub rule: String,
    pub created_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<i64>,
    pub status: PermissionStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Once,
    Always,
    Deny,
}

/// Uma página de mensagens, da mais antiga para a mais nova.
#[derive(Clone, Debug, Default)]
pub struct Page {
    pub messages: Vec<Arc<Message>>,
    /// Passe em [`Messages::before`] para a página anterior; `None` quando não há mais.
    pub before: Option<i64>,
}

pub struct Chats;
pub struct GetChat(pub String);
pub struct Messages {
    pub chat: String,
    pub before: Option<i64>,
    pub limit: usize,
}
/// Os chats em que alguma mensagem ou o título contém o texto.
pub struct SearchChats(pub String);
#[derive(Default)]
pub struct CreateChat {
    pub provider: Provider,
    pub model: String,
    pub mode: Mode,
    pub effort: Option<Effort>,
    pub project_id: Option<String>,
    /// Vazio: o título sai da primeira mensagem.
    pub title: String,
    pub agent: String,
    /// Sem memória: nem lê nem aprende.
    pub forget: bool,
    /// A quem o chat pertence (`questId`, `agentId`, `teamId`...) e o que mais o dono quiser guardar. Veja [`ChatHead::is_listed`].
    pub extra: Extra,
}
/// Só os campos preenchidos mudam.
#[derive(Default)]
pub struct UpdateChat {
    pub chat: String,
    pub title: Option<String>,
    pub model: Option<String>,
    pub mode: Option<Mode>,
    pub effort: Option<Option<Effort>>,
}
pub struct SwitchProvider {
    pub chat: String,
    pub provider: Provider,
}
/// `project: None` leva a conversa para o Espaço pessoal.
pub struct MoveChat {
    pub chat: String,
    pub project: Option<String>,
}
pub struct DeleteChat(pub String);
/// Responde assim que o turno começa; o resto chega por eventos.
#[derive(Default)]
pub struct SendMessage {
    pub chat: String,
    pub text: String,
    /// Os ids dos anexos já preparados.
    pub attachments: Vec<String>,
}
/// Manda uma mensagem e espera a resposta inteira. Para serviços: as telas usam [`SendMessage`] e os eventos.
pub struct AskChat {
    pub chat: String,
    pub text: String,
}
pub struct StopChat(pub String);
pub struct AnswerPermission {
    pub id: String,
    pub decision: Decision,
}
/// Os chats que estão respondendo agora.
pub struct Running;
/// Uma IA que já respondeu e espera as tarefas em segundo plano dela. Muda com `Domain::Following`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Following {
    pub chat: String,
    /// Quando ela desiste de esperar.
    pub until: i64,
    pub tasks: Vec<BackgroundTask>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BackgroundTask {
    pub task_id: String,
    pub label: String,
}
/// Os chats que esperam tarefas em segundo plano.
pub struct FollowingChats;
/// Encerra uma tarefa em segundo plano de um chat cuja IA ainda está viva.
pub struct StopTask {
    pub chat: String,
    pub task: String,
}
/// A conversa inteira em Markdown.
pub struct ExportChat(pub String);

/// Continua a conversa no terminal da IA, na mesma sessão e com o mesmo acesso.
pub struct OpenTerminal(pub String);

request! {
    OpenTerminal => ();
    Chats => Vec<ChatHead>;
    GetChat => ChatHead;
    Messages => Page;
    SearchChats => Vec<String>;
    CreateChat => ChatHead;
    UpdateChat => ChatHead;
    SwitchProvider => ChatHead;
    MoveChat => ChatHead;
    DeleteChat => ();
    SendMessage => ();
    AskChat => Arc<Message>;
    StopChat => ();
    AnswerPermission => ();
    Running => Vec<String>;
    FollowingChats => Vec<Following>;
    StopTask => ();
    ExportChat => String;
}
