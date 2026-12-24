//! Criar, mudar, mover e apagar conversas.

use anyhow::{Result, bail};
use serde_json::json;
use vesta_contract::{
    Event,
    ai::{Mode, Provider},
    attachments::RemoveAttachments,
    chat::*,
    memory::{ForgetChatMemory, HandoffFrom, MemoryHandoff},
    new_id, now,
};

use crate::{Chats, handoff};

const MAX_TITLE: usize = 100;
const MAX_MODEL: usize = 120;

impl Chats {
    pub async fn create(&self, new: CreateChat) -> Result<ChatHead> {
        if let Some(project) = &new.project_id {
            self.project(project).await?;
        }
        let chat = ChatHead {
            id: new_id(),
            provider: new.provider,
            model: new.model,
            mode: new.mode,
            effort: new.effort,
            project_id: new.project_id,
            title: if new.title.is_empty() { ChatHead::default().title } else { new.title },
            agent: new.agent,
            memory: !new.forget,
            extra: new.extra,
            created_at: now(),
            updated_at: now(),
            ..Default::default()
        };
        self.save(&chat)?;
        Ok(chat)
    }

    pub fn update(&self, change: UpdateChat) -> Result<ChatHead> {
        let only_title = change.model.is_none() && change.mode.is_none() && change.effort.is_none();
        if !only_title {
            self.must_be_idle(&change.chat, "mudar o modelo ou o acesso")?;
        }
        let mut chat = self.store.chat(&change.chat)?;
        if let Some(title) = change.title {
            let title: String = title.trim().chars().take(MAX_TITLE).collect();
            chat.title = if title.is_empty() { ChatHead::default().title } else { title };
        }
        if let Some(model) = change.model {
            chat.model = model.trim().chars().take(MAX_MODEL).collect();
        }
        if let Some(mode) = change.mode {
            if chat.provider == Provider::Drael && mode == Mode::Ask {
                bail!("O Drael não pergunta antes de agir. Use Consultar ou Acesso completo.");
            }
            chat.mode = mode;
        }
        if let Some(effort) = change.effort {
            chat.effort = effort;
        }
        self.save(&chat)?;
        Ok(chat)
    }

    /// Outra IA continua a conversa: a próxima mensagem leva o histórico.
    pub fn switch(&self, change: SwitchProvider) -> Result<ChatHead> {
        self.must_be_idle(&change.chat, "trocar a IA")?;
        let mut chat = self.store.chat(&change.chat)?;
        if chat.provider == change.provider {
            return Ok(chat);
        }
        // Confere antes de mudar: um histórico grande demais não pode deixar o chat pela metade.
        handoff::history(&self.store, &chat.id, handoff::Reason::Provider)?;
        let from = HandoffFrom::Provider(chat.provider);
        self.leave_session(&mut chat, handoff::Reason::Provider);
        chat.provider = change.provider;
        chat.model =
            if change.provider == Provider::OpenCode { "drael/drael-v1".into() } else { String::new() };
        chat.agent.clear();
        if chat.provider == Provider::Drael && chat.mode == Mode::Ask {
            chat.mode = Mode::Read;
        }
        self.save(&chat)?;
        self.tell(MemoryHandoff { chat: chat.id.clone(), from });
        Ok(chat)
    }

    pub async fn move_to(&self, change: MoveChat) -> Result<ChatHead> {
        self.must_be_idle(&change.chat, "mover a conversa")?;
        let mut chat = self.store.chat(&change.chat)?;
        if chat.project_id == change.project {
            return Ok(chat);
        }
        if !chat.is_listed() {
            bail!("Esta conversa pertence a outra tela e fica no projeto dela");
        }
        if let Some(project) = &change.project {
            self.project(project).await?;
        }
        let from = match &chat.project_id {
            Some(id) => self.project(id).await.ok().map(|p| p.name),
            None => None,
        };
        self.leave_session(&mut chat, handoff::Reason::Project);
        chat.project_id = change.project;
        self.save(&chat)?;
        self.tell(MemoryHandoff { chat: chat.id.clone(), from: HandoffFrom::Project(from) });
        Ok(chat)
    }

    /// A sessão nativa e o que foi liberado valem para a IA e a pasta em que nasceram: não seguem o chat.
    fn leave_session(&self, chat: &mut ChatHead, reason: handoff::Reason) {
        let past = json!({
            "provider": chat.provider, "model": chat.model, "sessionId": chat.session_id,
            "projectId": chat.project_id, "endedAt": now(),
        });
        let history = chat.extra.entry("providerHistory").or_insert_with(|| json!([]));
        if let Some(list) = history.as_array_mut() {
            list.push(past);
        }
        chat.session_id = None;
        chat.permission_rules.clear();
        chat.handoff_pending = true;
        chat.handoff_reason = Some(reason.id().into());
        chat.updated_at = now();
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        self.must_be_idle(id, "excluir a conversa")?;
        self.store.delete_chat(id)?;
        self.tell(ForgetChatMemory { chat: id.into() });
        self.tell(RemoveAttachments(id.into()));
        self.hub.emit(Event::ChatRemoved { chat: id.into() });
        Ok(())
    }
}
