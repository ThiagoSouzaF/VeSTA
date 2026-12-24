//! O motor: grava as quests, abre o chat de cada etapa e reage ao fim de cada turno.

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use serde_json::Value;
use tokio::sync::{Mutex, MutexGuard};
use vesta_contract::{
    Event,
    ai::{Connection, Connections, Mode, Provider},
    chat::*,
    event::Domain,
    memory::{NoteKind, SaveNote},
    quests::*,
    redact::redact,
    settings::GetSettings,
};
use vesta_hub::Hub;
use vesta_store::Store;

use crate::{edit, flow, model, plan};

pub const DOCS: &str = "quests";
const MAX_TITLE: usize = 100;

pub struct Engine {
    pub hub: Hub,
    pub store: Store,
    /// Uma mudança de quest por vez: eventos de turno e pedidos chegam ao mesmo tempo.
    lock: Mutex<()>,
}

impl Engine {
    pub fn new(hub: Hub, store: Store) -> Self {
        Self { hub, store, lock: Mutex::default() }
    }

    pub async fn lock(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().await
    }

    /// Da mais nova para a mais antiga. Uma quest ilegível fica de fora sem esconder as outras, e segue no banco.
    pub fn all(&self) -> Result<Vec<Quest>> {
        let docs: Vec<Value> = self.store.docs(DOCS)?;
        let mut list: Vec<Quest> = docs
            .into_iter()
            .filter_map(|doc| {
                serde_json::from_value(doc).inspect_err(|e| eprintln!("Quest ilegível: {e}")).ok()
            })
            .collect();
        list.sort_by_key(|q| std::cmp::Reverse(q.created_at));
        Ok(list)
    }

    pub fn get(&self, id: &str) -> Result<Quest> {
        self.store.doc(DOCS, id)?.context("Quest não encontrada")
    }

    pub fn save(&self, q: &mut Quest) -> Result<()> {
        q.updated_at = vesta_contract::now();
        self.store.save_doc(DOCS, &q.id, q)?;
        self.hub.emit(Event::Changed(Domain::Quests));
        Ok(())
    }

    pub async fn usable(&self) -> Result<Vec<Connection>> {
        Ok(edit::usable(self.hub.ask(Connections::default()).await?))
    }

    async fn new_chat(&self, q: &Quest, chat: CreateChat, extra: &[(&str, &str)]) -> Result<ChatHead> {
        let title: String = chat.title.chars().take(MAX_TITLE).collect();
        let mut chat = CreateChat { title, project_id: q.project_id.clone(), ..chat };
        chat.extra.insert("questId".into(), q.id.clone().into());
        for (key, value) in extra {
            chat.extra.insert((*key).into(), (*value).into());
        }
        self.hub.ask(chat).await
    }

    /// O chat da própria quest: só consulta e fora da memória. Trocar de IA abre outro.
    pub async fn ensure_lead(
        &self,
        q: &mut Quest,
        provider: Option<Provider>,
        chosen: &str,
    ) -> Result<ChatHead> {
        let current = q.lead_chat_id.as_deref().and_then(|id| self.store.chat(id).ok());
        if let Some(chat) = current.as_ref().filter(|c| provider.is_none_or(|p| c.provider == p)) {
            return Ok(chat.clone());
        }
        // Quests de antes deste chat existir: o do planejamento passa a ser o da quest.
        let planned = q.planning.as_ref().and_then(|p| self.store.chat(&p.chat_id).ok());
        if let Some(mut chat) = planned.filter(|_| current.is_none() && provider.is_none()) {
            chat.extra.insert("questRole".into(), "lead".into());
            self.store.save_chat(&chat)?;
            q.lead_chat_id = Some(chat.id.clone());
            return Ok(chat);
        }
        let provider = match provider {
            Some(provider) => provider,
            None => {
                let first = self.usable().await?.first().map(|c| c.provider);
                first.context("Instale uma IA na tela Conexões para conversar sobre a quest")?
            }
        };
        let title = format!("Quest: {}", q.title);
        let new = CreateChat {
            provider,
            model: chosen.into(),
            mode: Mode::Read,
            title,
            forget: true,
            ..Default::default()
        };
        let chat = self.new_chat(q, new, &[("questRole", "lead")]).await?;
        q.lead_chat_id = Some(chat.id.clone());
        Ok(chat)
    }

    async fn send(&self, chat: &str, text: String) -> Result<()> {
        self.hub.ask(SendMessage { chat: chat.into(), text, ..Default::default() }).await
    }

    /// A ideia chega no chat da quest: o turno de planejamento é a primeira mensagem dele. Grava a quest.
    pub async fn plan(&self, q: &mut Quest, provider: Provider, chosen: &str) -> Result<()> {
        let usable = self.usable().await?;
        if usable.iter().all(|c| c.provider != provider) {
            bail!("Esta IA não está instalada. Confira as Conexões.");
        }
        if q.goal.is_empty() {
            bail!("Descreva o objetivo para planejar");
        }
        let mut chat = self.ensure_lead(q, Some(provider), chosen).await?;
        if self.hub.ask(Running).await?.contains(&chat.id) {
            bail!("O chat da quest está respondendo; aguarde ou pare a resposta");
        }
        let unused = self.store.messages(&chat.id, None, 1)?.messages.is_empty();
        if chat.model != chosen && unused {
            chat.model = chosen.into();
            self.store.save_chat(&chat)?;
        }
        q.planning = Some(Planning {
            chat_id: chat.id.clone(),
            provider,
            status: PlanStatus::Running,
            started_at: vesta_contract::now(),
            ..Default::default()
        });
        model::log(q, format!("Planejando com {}…", provider.id()));
        // Gravado antes de enviar: o resumo do chat da quest não vai junto do pedido de plano.
        self.save(q)?;
        if let Err(e) = self.send(&chat.id, plan::plan_prompt(q, &usable)).await {
            self.plan_failed(q, redact(&e.to_string()));
            self.save(q)?;
        }
        Ok(())
    }

    fn plan_failed(&self, q: &mut Quest, error: String) {
        q.auto_start = false;
        model::log(q, format!("Falha no planejamento: {error}"));
        if let Some(planning) = &mut q.planning {
            planning.status = PlanStatus::Error;
            planning.error = Some(error);
        }
    }

    async fn start_step(&self, q: &mut Quest, id: &str) -> Result<()> {
        let step = q.step(id).context("A etapa sumiu do plano")?.clone();
        let new = CreateChat {
            provider: step.provider,
            model: step.model.clone(),
            mode: step.mode,
            title: format!("Quest: {} — {}", q.title, step.title),
            ..Default::default()
        };
        let chat = match self.new_chat(q, new, &[("stepId", id)]).await {
            Ok(chat) => chat,
            Err(e) => {
                flow::fail_step(q, id, &redact(&e.to_string()));
                return Ok(());
            }
        };
        let prompt = plan::step_prompt(q, &step);
        flow::begin_step(q, id, chat.id.clone());
        // Gravada antes de enviar: o fim do turno precisa achar a etapa.
        self.save(q)?;
        // Se o turno nem começa (sem CLI, projeto apagado...) não haverá aviso de fim.
        if let Err(e) = self.send(&chat.id, prompt).await {
            flow::fail_step(q, id, &redact(&e.to_string()));
        }
        Ok(())
    }

    /// Começa tudo o que está pronto (até o limite em paralelo) e acerta a situação da quest.
    pub async fn advance(&self, q: &mut Quest) -> Result<()> {
        for _ in 0..MAX_STEPS + 2 {
            let Some(id) = flow::ready_steps(q).into_iter().next() else { break };
            self.start_step(q, &id).await?;
        }
        flow::evaluate(q);
        Ok(())
    }

    pub async fn stop(&self, chat: &str) {
        // Parar um chat que já não existe não é erro.
        let _ = self.hub.ask(StopChat(chat.into())).await;
    }

    /// Só interessam os turnos de chats que pertencem a uma quest.
    pub async fn turn_ended(self: &Arc<Self>, chat_id: &str, status: TurnStatus) -> Result<()> {
        let Ok(chat) = self.store.chat(chat_id) else { return Ok(()) };
        let text = |key| chat.extra.get(key).and_then(Value::as_str);
        let Some(quest) = text("questId") else { return Ok(()) };
        let _guard = self.lock().await;
        let Some(mut q) = self.store.doc::<Quest>(DOCS, quest)? else { return Ok(()) };
        let reply = self.store.messages(chat_id, None, 1)?.messages.pop();
        let reply = reply.filter(|m| m.role == Role::Assistant);
        let error = reply.as_ref().and_then(|m| m.error.clone());
        let answer = reply.map(|m| m.text.clone()).unwrap_or_default();

        if matches!(text("questRole"), Some("plan" | "lead")) {
            let planning = q.planning.as_ref().is_some_and(|p| p.chat_id == chat_id) && q.planning_running();
            if !planning || q.status != QuestStatus::Draft {
                return Ok(());
            }
            if status != TurnStatus::Done || answer.is_empty() {
                let error = error.unwrap_or_else(|| "O planejamento não terminou.".into());
                self.plan_failed(&mut q, error);
            } else {
                self.plan_ready(&mut q, &answer).await?;
            }
            return self.save(&mut q);
        }

        // Cancelada, refeita ou pulada no meio do caminho: a resposta não vale mais.
        let step = q.steps.iter().find(|s| {
            Some(s.id.as_str()) == text("stepId")
                && s.chat_id.as_deref() == Some(chat_id)
                && s.status == StepStatus::Running
        });
        let Some(id) = step.map(|s| s.id.clone()) else { return Ok(()) };
        match status {
            TurnStatus::Done => {
                flow::finish_step(&mut q, &id, &plan::extract_result(&answer));
                self.remember(&q, &id);
            }
            TurnStatus::Cancelled => flow::fail_step(&mut q, &id, "A resposta foi interrompida."),
            _ => flow::fail_step(&mut q, &id, &error.unwrap_or_else(|| "A IA falhou.".into())),
        }
        self.advance(&mut q).await?;
        self.save(&mut q)
    }

    async fn plan_ready(&self, q: &mut Quest, answer: &str) -> Result<()> {
        let (steps, warnings) = match plan::parse_plan(answer, &self.usable().await?) {
            Ok(plan) => plan,
            Err(e) => {
                self.plan_failed(q, e.to_string());
                return Ok(());
            }
        };
        let count = steps.len();
        q.steps = steps;
        if let Some(planning) = &mut q.planning {
            (planning.status, planning.error, planning.warnings) = (PlanStatus::Done, None, warnings);
        }
        if !std::mem::take(&mut q.auto_start) {
            model::log(q, format!("Plano pronto: {count} etapa(s). Revise e inicie."));
            return Ok(());
        }
        model::log(q, format!("Plano pronto: {count} etapa(s). Iniciando, como pedido no chat."));
        match flow::start(q) {
            Ok(()) => self.advance(q).await?,
            Err(e) => model::log(q, format!("Não foi possível iniciar: {e}")),
        }
        Ok(())
    }

    /// O resultado de cada etapa vira uma nota da memória do projeto. Gravada à parte: o servidor da memória pode
    /// demorar a subir, e a próxima etapa não espera por ele.
    fn remember(self: &Arc<Self>, q: &Quest, id: &str) {
        let Some(step) = q.step(id) else { return };
        let chosen = if step.model.is_empty() { String::new() } else { format!(" ({})", step.model) };
        let note = SaveNote {
            id: None,
            kind: NoteKind::Note,
            project: q.project_id.clone(),
            title: format!("Quest: {} — {}", q.title, step.title),
            body: redact(&format!("IA: {}{chosen}\n\n{}", step.provider.id(), step.result)),
        };
        let (engine, quest, title) = (self.clone(), q.id.clone(), step.title.clone());
        self.hub.spawn(async move {
            if let Err(e) = engine.save_note(note).await {
                let _guard = engine.lock().await;
                if let Ok(mut q) = engine.get(&quest) {
                    let why = redact(&e.to_string());
                    model::log(&mut q, format!("Memória indisponível para \"{title}\": {why}"));
                    if let Err(e) = engine.save(&mut q) {
                        eprintln!("Quest não gravada: {e:#}");
                    }
                }
            }
        });
    }

    async fn save_note(&self, note: SaveNote) -> Result<()> {
        if self.hub.ask(GetSettings).await?.memory_enabled {
            self.hub.ask(note).await?;
        }
        Ok(())
    }

    /// App reaberto: nada fica preso em "rodando".
    pub fn recover(&self) -> Result<()> {
        for mut q in self.all()? {
            if flow::reconcile(&mut q) {
                self.save(&mut q)?;
            }
        }
        Ok(())
    }
}
