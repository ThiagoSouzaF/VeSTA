use std::sync::Arc;

use crate::{
    chat::{Activity, ChatHead, Message, Permission, Subagent, TurnStatus},
    voice::VoiceEvent,
};

/// O que aconteceu. Cada evento carrega só o que mudou, nunca o estado inteiro.
#[derive(Clone, Debug)]
pub enum Event {
    /// Um chat nasceu ou mudou (título, IA, modo, projeto...).
    ChatChanged(ChatHead),
    ChatRemoved {
        chat: String,
    },
    /// Uma mensagem nova, ou uma existente que mudou por inteiro.
    Message {
        chat: String,
        message: Arc<Message>,
    },
    /// Mais um pedaço do texto da resposta.
    Text {
        chat: String,
        message: String,
        text: String,
    },
    Activity {
        chat: String,
        message: String,
        activity: Activity,
    },
    Subagent {
        chat: String,
        message: String,
        subagent: Subagent,
    },
    Permission(Permission),
    TurnStarted {
        chat: String,
    },
    TurnEnded {
        chat: String,
        status: TurnStatus,
    },
    /// A pessoa abriu o VeSTA de novo: a janela que já existe vem para a frente.
    Called,
    Voice(VoiceEvent),
    /// Algo de um domínio mudou: quem mostra aquele domínio pede os dados de novo.
    Changed(Domain),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Domain {
    Agents,
    Projects,
    Settings,
    Usage,
    Connections,
    Memory,
    Skills,
    Systems,
    Backup,
    Remote,
    Quests,
    Teams,
    Voice,
    Places,
    /// O refino automático: agenda e revisões.
    Refine,
    /// Os chats que esperam tarefas em segundo plano.
    Following,
}
