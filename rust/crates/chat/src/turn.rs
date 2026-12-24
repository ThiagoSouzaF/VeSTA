//! Um turno: da mensagem da pessoa ao fim da resposta.
//!
//! O processo do Claude pode viver mais que o turno, esperando tarefas em segundo plano. Por isso quem conduz aqui é a
//! [`Conversation`], dona do processo: cada resposta que ele der (a pedida, as que ele começa sozinho e as novas
//! mensagens da pessoa) passa por ela.

mod answer;
mod drive;

use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use serde_json::json;
use tokio::{sync::mpsc, time::sleep_until};
use vesta_ai::{Control, Prompt, Session, Signal, Turn};
use vesta_contract::{
    Event,
    attachments::{Attachment, CommitAttachments},
    chat::*,
    event::Domain,
    memory::{MemoryTurnEnded, MemoryTurnStarted},
    new_id, now,
    settings::GetSettings,
    systems::{BudgetOver, SystemSpent},
    usage::{RecordCost, RecordRateLimit, Tokens},
};

use crate::{
    Chats, Live, Phase,
    context::{self, Asked, Context as Extras},
    handoff, settle,
};

const MAX_TEXT: usize = 50_000;
const MAX_TITLE: usize = 55;
/// De quanto em quanto tempo uma resposta em andamento vai para o disco.
const SAVE_EVERY: Duration = Duration::from_secs(2);
/// Respostas do mesmo processo que ainda podem receber novidades de uma tarefa em segundo plano.
const MAX_RECENT: usize = 30;

pub async fn send(chats: &Arc<Chats>, mut message: SendMessage) -> Result<()> {
    message.text = message.text.trim().chars().take(MAX_TEXT).collect();
    if message.text.is_empty() && message.attachments.is_empty() {
        bail!("Digite uma mensagem");
    }
    let chat = message.chat.clone();
    let (say, inbox) = mpsc::unbounded_channel();
    {
        let mut live = chats.live();
        if let Some(turn) = live.get_mut(&chat) {
            if turn.phase != Phase::Following {
                bail!("Este chat já está respondendo");
            }
            // O processo que acompanha as tarefas recebe a mensagem: mesma sessão, mesmas tarefas.
            turn.phase = Phase::Answering;
            turn.say.send(message).context("O acompanhamento já tinha terminado. Envie de novo.")?;
            return Ok(());
        }
        // A vaga é tomada antes de qualquer espera, para duas mensagens nunca abrirem duas IAs no mesmo chat.
        live.insert(
            chat.clone(),
            Live { control: None, say, phase: Phase::Answering, following: Following::default() },
        );
    }
    match open(chats, message).await {
        Ok((conversation, first)) => {
            chats.hub.spawn(conversation.run(first, inbox));
            Ok(())
        }
        Err(error) => {
            chats.live().remove(&chat);
            Err(error)
        }
    }
}

/// Manda a mensagem e devolve a resposta quando ela termina, tenha dado certo ou não.
pub async fn ask(chats: &Arc<Chats>, AskChat { chat, text }: AskChat) -> Result<Arc<Message>> {
    // Escuta antes de mandar: uma resposta instantânea não se perde.
    let mut events = chats.hub.listen();
    send(chats, SendMessage { chat: chat.clone(), text, ..Default::default() }).await?;
    while let Some(event) = events.recv().await {
        match event {
            Event::TurnEnded { chat: ended, .. } if ended == chat => {
                let last = chats.store.messages(&chat, None, 1)?.messages.pop();
                return last.context("A resposta não foi gravada");
            }
            Event::ChatRemoved { chat: gone } if gone == chat => break,
            _ => {}
        }
    }
    bail!("A conversa foi encerrada antes da resposta")
}

/// O que falta para chamar a IA. Juntar o contexto pode demorar, e a mensagem já está na tela.
struct First {
    cwd: PathBuf,
    asked: Asked,
    history: Option<String>,
}

async fn open(chats: &Arc<Chats>, message: SendMessage) -> Result<(Conversation, First)> {
    let chat = chats.store.chat(&message.chat)?;
    let cwd = workdir(chats, &chat).await?;
    let history = handoff::preamble(&chats.store, &chat)?;
    let settings = chats.hub.ask(GetSettings).await?;
    let attachments = commit(chats, &message).await?;
    let mut conversation = Conversation {
        chats: chats.clone(),
        chat,
        answer: Message::default(),
        recent: Vec::new(),
        tasks: Vec::new(),
        saved: Instant::now(),
        follow_for: Duration::from_secs(u64::from(settings.follow_minutes) * 60),
        follow_max: settings.follow_max as usize,
        until: None,
        has_system: false,
        over: None,
    };
    let asked = Asked { text: message.text, attachments };
    conversation.begin(Some(&asked))?;
    Ok((conversation, First { cwd, asked, history }))
}

async fn commit(chats: &Chats, message: &SendMessage) -> Result<Vec<Attachment>> {
    if message.attachments.is_empty() {
        return Ok(Vec::new());
    }
    let request = CommitAttachments { chat: message.chat.clone(), ids: message.attachments.clone() };
    chats.hub.ask(request).await
}

/// A mesma conversa no terminal da IA. O modelo, a sessão e o acesso são os do chat.
pub async fn terminal(chats: &Chats, chat: &str) -> Result<()> {
    let chat = chats.store.chat(chat)?;
    vesta_ai::terminal(&Turn {
        provider: chat.provider,
        cwd: workdir(chats, &chat).await?,
        model: chat.model,
        mode: chat.mode,
        effort: chat.effort,
        session: chat.session_id,
        ..Default::default()
    })
}

async fn workdir(chats: &Chats, chat: &ChatHead) -> Result<PathBuf> {
    // Um agent de equipe trabalha na cópia do projeto que o VeSTA fez para ele.
    let own = chat.extra.get("workdir").and_then(|v| v.as_str()).map(PathBuf::from);
    if let Some(own) = own.filter(|dir| dir.is_dir()) {
        return Ok(own);
    }
    let Some(project) = &chat.project_id else {
        fs::create_dir_all(&chats.workspace)?;
        return Ok(chats.workspace.clone());
    };
    let dir = PathBuf::from(chats.project(project).await?.path);
    if !dir.is_dir() {
        bail!("A pasta do projeto não está disponível");
    }
    Ok(dir)
}

struct Conversation {
    chats: Arc<Chats>,
    chat: ChatHead,
    /// A resposta em andamento, ou a última que terminou.
    answer: Message,
    /// As respostas anteriores deste processo.
    recent: Vec<Message>,
    tasks: Vec<BackgroundTask>,
    saved: Instant,
    follow_for: Duration,
    follow_max: usize,
    /// Quando parar: o fim do orçamento durante a resposta, ou o do acompanhamento depois dela.
    until: Option<Instant>,
    has_system: bool,
    over: Option<BudgetOver>,
}
