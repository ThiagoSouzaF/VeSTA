//! Uma resposta, do começo ao fim: o que vai para o disco e o que as telas ficam sabendo.

use super::*;

impl Conversation {
    /// Começa uma resposta: à mensagem da pessoa, ou por conta da IA quando uma tarefa termina.
    pub(super) fn begin(&mut self, asked: Option<&Asked>) -> Result<()> {
        let id = self.chat.id.clone();
        if let Some(Asked { text, attachments }) = asked {
            let mut message =
                Message { id: new_id(), text: text.clone(), created_at: now(), ..Default::default() };
            if !attachments.is_empty() {
                message.extra.insert("attachments".into(), json!(attachments));
            }
            self.chats.store.save_message(&id, &message)?;
            self.emit(Event::Message { chat: id.clone(), message: Arc::new(message) });
            self.chats.tell(MemoryTurnStarted { chat: id.clone(), text: text.clone() });
        }
        (self.until, self.over) = (None, None);
        let answer = Message {
            id: new_id(),
            role: Role::Assistant,
            status: TurnStatus::Running,
            provider: Some(self.chat.provider),
            model: self.chat.model.clone(),
            created_at: now(),
            ..Default::default()
        };
        let past = std::mem::replace(&mut self.answer, answer);
        if !past.id.is_empty() {
            self.recent.push(past);
            if self.recent.len() > MAX_RECENT {
                self.recent.remove(0);
            }
        }
        if let Some(live) = self.chats.live().get_mut(&id)
            && live.phase == Phase::Following
        {
            live.phase = Phase::Answering;
        }
        self.emit(Event::Changed(Domain::Following));
        self.save_answer()?;
        self.emit(Event::Message { chat: id.clone(), message: Arc::new(self.answer.clone()) });
        let title = asked.map(title_of).filter(|title| !title.is_empty());
        self.change_chat(|chat| {
            chat.updated_at = now();
            if let Some(title) = title.filter(|_| chat.title == ChatHead::default().title) {
                chat.title = title;
            }
        })?;
        self.emit(Event::TurnStarted { chat: id });
        Ok(())
    }

    pub(super) fn end(&mut self, text: String, error: Option<String>, following: bool) -> Result<()> {
        let id = self.chat.id.clone();
        self.chats.permissions.cancel(&self.chats, &id, PermissionStatus::Expired);
        let stopped = self.stopping();
        let error = self.over.map(over_budget).or(error);
        if !text.is_empty() {
            self.answer.text = text;
        }
        let status = match &error {
            _ if stopped => TurnStatus::Cancelled,
            Some(_) => TurnStatus::Error,
            None => TurnStatus::Done,
        };
        self.answer.error = error.filter(|_| !stopped);
        let tracked = if following { self.tasks.clone() } else { Vec::new() };
        settle::message(&mut self.answer, status, &tracked);
        self.save_answer()?;
        self.until = following.then(|| Instant::now() + self.follow_for);
        if following && let Some(live) = self.chats.live().get_mut(&id) {
            live.phase = Phase::Following;
        }
        self.show_following();
        self.change_chat(|chat| match status {
            TurnStatus::Done => chat.handoff_pending = false,
            // A sessão nova não recebeu o histórico até o fim: a próxima tentativa começa de novo com ele.
            _ if chat.handoff_pending => chat.session_id = None,
            _ => {}
        })?;
        let answer = Arc::new(self.answer.clone());
        self.emit(Event::Message { chat: id.clone(), message: answer.clone() });
        self.chats.tell(MemoryTurnEnded { chat: id.clone(), reply: answer });
        self.emit(Event::TurnEnded { chat: id, status });
        if following && self.chats.following().len() > self.follow_max {
            let max = self.follow_max;
            self.leave(format!("Já há {max} conversas acompanhando processos, o limite das Preferências."))?;
        }
        Ok(())
    }

    /// Mostra o que a IA espera, e até quando.
    pub(super) fn show_following(&self) {
        let Some(until) = self.until else { return };
        let left = until.saturating_duration_since(Instant::now()).as_millis() as i64;
        let chat = self.chat.id.clone();
        if let Some(live) = self.chats.live().get_mut(&chat) {
            live.following = Following { chat, until: now() + left, tasks: self.tasks.clone() };
        }
        self.emit(Event::Changed(Domain::Following));
    }

    /// O processo terminou. Se foi no meio de uma resposta, ela termina aqui.
    pub(super) fn finish(mut self, error: Option<String>) {
        let id = self.chat.id.clone();
        if self.answer.status == TurnStatus::Running {
            let error = error.or_else(|| Some("A IA encerrou antes de terminar a resposta.".into()));
            if let Err(error) = self.end(String::new(), error, false) {
                // Sem disco para gravar, a tela ainda precisa saber que acabou.
                self.answer.error = Some(error.to_string());
                settle::message(&mut self.answer, TurnStatus::Error, &[]);
                self.emit(Event::Message { chat: id.clone(), message: Arc::new(self.answer.clone()) });
                self.emit(Event::TurnEnded { chat: id.clone(), status: TurnStatus::Error });
            }
        }
        let answers = self.recent.iter_mut().chain([&mut self.answer]);
        for message in answers.filter(|m| !m.id.is_empty()) {
            // Uma falha aqui só deixa a marca antiga na tarefa; `recover` não depende dela.
            if settle::detach(message) && self.chats.store.save_message(&id, message).is_ok() {
                let message = Arc::new(message.clone());
                self.chats.hub.emit(Event::Message { chat: id.clone(), message });
            }
        }
        self.chats.live().remove(&id);
        self.emit(Event::Changed(Domain::Following));
    }

    pub(super) fn count(&mut self, tokens: Tokens) {
        let turn = self.answer.usage.is_none();
        self.answer.usage.get_or_insert_default().add(&tokens);
        self.chats.tell(RecordCost { provider: self.chat.provider, tokens, turn });
    }

    /// A mensagem a que uma novidade pertence: a resposta atual, ou uma anterior que começou a tarefa.
    pub(super) fn owner(&mut self, has: impl Fn(&Message) -> bool) -> &mut Message {
        if has(&self.answer) {
            return &mut self.answer;
        }
        match self.recent.iter().rposition(has) {
            Some(i) => &mut self.recent[i],
            None => &mut self.answer,
        }
    }

    /// Muda o chat a partir do que está gravado: a pessoa pode ter renomeado durante a resposta.
    pub(super) fn change_chat(&mut self, change: impl FnOnce(&mut ChatHead)) -> Result<()> {
        self.chat = self.chats.store.chat(&self.chat.id)?;
        change(&mut self.chat);
        self.chats.save(&self.chat)
    }

    pub(super) fn save_answer(&mut self) -> Result<()> {
        self.saved = Instant::now();
        self.chats.store.save_message(&self.chat.id, &self.answer)
    }

    pub(super) fn save_sometimes(&mut self) -> Result<()> {
        if self.answer.status != TurnStatus::Running || self.saved.elapsed() >= SAVE_EVERY {
            for message in &self.recent {
                self.chats.store.save_message(&self.chat.id, message)?;
            }
            self.save_answer()?;
        }
        Ok(())
    }

    pub(super) fn emit(&self, event: Event) {
        self.chats.hub.emit(event);
    }
}

fn over_budget(over: BudgetOver) -> String {
    format!("{} Aumente o orçamento ou desligue o sistema.", over.message())
}

fn title_of(asked: &Asked) -> String {
    let text = match asked.attachments.first() {
        Some(file) if asked.text.is_empty() => &file.name,
        _ => &asked.text,
    };
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(MAX_TITLE).collect()
}
