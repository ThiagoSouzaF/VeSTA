//! O caminho de um processo: cada sinal da IA e cada mensagem da pessoa, até ele terminar.

use super::*;

impl Conversation {
    pub(super) async fn run(mut self, first: First, mut inbox: mpsc::UnboundedReceiver<SendMessage>) {
        let mut error = self.drive(first, &mut inbox).await.err().map(|e| e.to_string());
        // Uma mensagem que chegou quando o processo já saía não some: aparece no chat com o erro.
        if let Ok(message) = inbox.try_recv() {
            let asked = Asked { text: message.text, attachments: Vec::new() };
            error = self.begin(Some(&asked)).err().map(|e| e.to_string());
            error.get_or_insert_with(|| "O acompanhamento já tinha terminado. Envie de novo.".into());
        }
        self.finish(error);
    }

    pub(super) async fn drive(
        &mut self,
        first: First,
        inbox: &mut mpsc::UnboundedReceiver<SendMessage>,
    ) -> Result<()> {
        let extras = context::gather(&self.chats.hub, &self.chat, first.asked, first.history).await?;
        self.learn(&extras)?;
        if self.stopping() {
            return Ok(());
        }
        let chat = &self.chat;
        let Session { mut signals, control } = (self.chats.start)(Turn {
            provider: chat.provider,
            cwd: first.cwd,
            prompt: extras.prompt,
            model: chat.model.clone(),
            agent: chat.agent.clone(),
            mode: chat.mode,
            effort: chat.effort,
            session: chat.session_id.clone(),
            read_dirs: extras.read_dirs,
            servers: extras.servers,
            env: extras.env,
            follow: true,
        })?;
        if let Some(live) = self.chats.live().get_mut(&self.chat.id) {
            live.control = Some(control.clone());
            // A pessoa pode ter parado enquanto a IA abria.
            if live.phase == Phase::Stopping {
                control.stop();
            }
        }
        let result = self.follow(&mut signals, &control, inbox).await;
        if result.is_err() {
            control.stop();
        }
        result
    }

    /// Leva cada sinal da IA e cada mensagem da pessoa até o processo terminar.
    pub(super) async fn follow(
        &mut self,
        signals: &mut mpsc::UnboundedReceiver<Signal>,
        control: &Control,
        inbox: &mut mpsc::UnboundedReceiver<SendMessage>,
    ) -> Result<()> {
        loop {
            let until = self.until;
            tokio::select! {
                signal = signals.recv() => match signal {
                    None | Some(Signal::Exited) => return Ok(()),
                    // O processo ainda leva um instante para fechar, mas o chat já pode receber outra mensagem.
                    Some(Signal::TurnEnded { text, error, following: false }) => return self.end(text, error, false),
                    Some(Signal::Cost(tokens)) => {
                        self.count(tokens);
                        self.spend(tokens, control).await;
                    }
                    Some(signal) => self.on(signal)?,
                },
                Some(message) = inbox.recv() => control.say(self.receive(message).await?),
                _ = sleep_until(until.unwrap_or_else(Instant::now).into()), if until.is_some() => {
                    self.until = None;
                    self.expire(control)?;
                }
            }
        }
    }

    /// Outra mensagem para o processo que ficou acompanhando.
    pub(super) async fn receive(&mut self, message: SendMessage) -> Result<Prompt> {
        let attachments = commit(&self.chats, &message).await;
        let lost = attachments.as_ref().err().map(|e| e.to_string());
        let asked = Asked { text: message.text, attachments: attachments.unwrap_or_default() };
        self.begin(Some(&asked))?;
        if let Some(error) = lost {
            self.answer.activities.push(context::note("file", "Os anexos não foram", error));
        }
        let extras = context::gather(&self.chats.hub, &self.chat, asked, None).await?;
        self.learn(&extras)?;
        Ok(extras.prompt)
    }

    /// Guarda no chat o que a sessão da IA passa a saber, e mostra na resposta o que foi junto.
    pub(super) fn learn(&mut self, extras: &Extras) -> Result<()> {
        if !extras.sent.is_empty() {
            self.change_chat(|chat| {
                for (key, value) in &extras.sent {
                    chat.extra.insert((*key).into(), value.clone());
                }
            })?;
        }
        self.has_system = extras.system.is_some();
        self.until = extras.system.as_ref().and_then(|s| s.left).map(|left| Instant::now() + left);
        if !extras.notes.is_empty() {
            self.answer.activities.extend(extras.notes.iter().cloned());
            self.save_answer()?;
            let (chat, message) = (self.chat.id.clone(), Arc::new(self.answer.clone()));
            self.emit(Event::Message { chat, message });
        }
        Ok(())
    }

    /// Conta o gasto no orçamento do sistema ligado, e para quando ele acaba.
    pub(super) async fn spend(&mut self, tokens: Tokens, control: &Control) {
        if !self.has_system || self.over.is_some() {
            return;
        }
        let new = tokens.input_tokens + tokens.output_tokens;
        // Sem resposta do serviço o turno segue: a conta volta no próximo.
        let request = SystemSpent { chat: self.chat.id.clone(), tokens: new };
        if let Ok(Some(over)) = self.chats.hub.ask(request).await {
            self.over = Some(over);
            control.stop();
        }
    }

    /// O tempo acabou.
    pub(super) fn expire(&mut self, control: &Control) -> Result<()> {
        if self.answer.status == TurnStatus::Running {
            self.over = Some(BudgetOver::Minutes);
            control.stop();
            return Ok(());
        }
        let minutes = self.follow_for.as_secs() / 60;
        self.leave(format!("Passou o limite de {minutes} min das Preferências."))
    }

    /// Deixa de acompanhar as tarefas em segundo plano. Elas continuam rodando no computador.
    pub(super) fn leave(&mut self, why: String) -> Result<()> {
        let detail = format!("{why} Os processos continuam rodando; peça para eu conferi-los quando quiser.");
        self.answer.activities.push(context::note("monitor", "Parei de acompanhar", detail));
        self.save_answer()?;
        let (chat, message) = (self.chat.id.clone(), Arc::new(self.answer.clone()));
        self.emit(Event::Message { chat, message });
        self.chats.stop_following(&self.chat.id);
        Ok(())
    }

    pub(super) fn stopping(&self) -> bool {
        self.chats.live().get(&self.chat.id).is_some_and(|live| live.phase == Phase::Stopping)
    }

    pub(super) fn on(&mut self, signal: Signal) -> Result<()> {
        let chat = self.chat.id.clone();
        match signal {
            Signal::Session(id) => {
                self.change_chat(|chat| chat.session_id = Some(id))?;
            }
            Signal::Text(text) => {
                self.answer.text += &text;
                self.emit(Event::Text { chat, message: self.answer.id.clone(), text });
                self.save_sometimes()?;
            }
            Signal::Activity(activity) => {
                let message =
                    self.owner(|m| m.activities.iter().any(|a| a.id.is_some() && a.id == activity.id));
                upsert(&mut message.activities, activity.clone(), |a| a.id.is_some() && a.id == activity.id);
                let message = message.id.clone();
                self.emit(Event::Activity { chat, message, activity });
                self.save_sometimes()?;
            }
            Signal::Subagent(subagent) => {
                let same = |s: &Subagent| s.tool_use_id == subagent.tool_use_id;
                let message = self.owner(|m| m.subagents.iter().any(same));
                upsert(&mut message.subagents, subagent.clone(), same);
                let message = message.id.clone();
                self.emit(Event::Subagent { chat, message, subagent });
                self.save_sometimes()?;
            }
            Signal::RateLimit { windows, plan } => {
                let provider = self.chat.provider;
                self.chats.tell(RecordRateLimit { provider, windows, plan_type: plan, replace: false });
            }
            Signal::Ask(ask, reply) => {
                // As regras podem ter mudado durante o turno ("sempre neste chat").
                let head = self.chats.store.chat(&chat)?;
                let permission = self.chats.permissions.ask(&head, head.provider, ask, reply);
                self.emit(Event::Permission(permission));
            }
            Signal::Tasks(tasks) => {
                self.tasks = tasks;
                self.show_following();
            }
            Signal::TurnStarted => self.begin(None)?,
            Signal::TurnEnded { text, error, following } => self.end(text, error, following)?,
            // Tratados por quem espera a IA.
            Signal::Cost(_) | Signal::Exited => {}
        }
        Ok(())
    }
}

fn upsert<T>(list: &mut Vec<T>, item: T, same: impl Fn(&T) -> bool) {
    match list.iter_mut().find(|x| same(x)) {
        Some(old) => *old = item,
        None => list.push(item),
    }
}
