//! Onde a pessoa escreve e escolhe a IA. Num chat novo as escolhas ficam aqui até a primeira mensagem criar a conversa.

use std::collections::HashMap;

use gpui_kit::{
    assets::IconName,
    component::input::{Escape, InputEvent, Textarea, TextareaState},
    *,
};
use vesta_contract::{
    Event,
    ai::{Connection, Connections, Mode, Provider},
    attachments::Attachment,
    chat::{ChatHead, CreateChat, GetChat, Running, SendMessage, StopChat, SwitchProvider, UpdateChat},
};

use super::{
    dictation::{Dictation, Said, spaced},
    slash::Slash,
};
use crate::{
    bridge::{ask, listen, notify, tell},
    kit::{Pressable, hud, icon_button},
    nav::{self, Route},
    theme::ActiveInk,
    zoom::{Zoom, zoomed},
};

/// O que a pessoa escreveu e ainda não mandou, por chat. Sair da tela não perde o texto.
#[derive(Default)]
struct Drafts(HashMap<String, Draft>);
impl Global for Drafts {}

#[derive(Clone, Default)]
struct Draft {
    text: String,
    files: Vec<Attachment>,
}

pub struct Composer {
    /// O chat aberto, ou o que vai nascer com a primeira mensagem.
    pub(super) chat: ChatHead,
    exists: bool,
    running: bool,
    sending: bool,
    pub(super) connections: Vec<Connection>,
    pub(super) input: Entity<TextareaState>,
    pub(super) slash: Slash,
    /// Os anexos prontos para ir com a mensagem.
    pub(super) files: Vec<Attachment>,
    dictation: Entity<Dictation>,
    _watch: [Subscription; 2],
}

impl Composer {
    pub fn new(
        chat: Option<String>,
        project: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let exists = chat.is_some();
        let chat = ChatHead { id: chat.unwrap_or_default(), project_id: project, ..Default::default() };
        let draft = cx.default_global::<Drafts>().0.get(&chat.id).cloned().unwrap_or_default();
        let input = cx.new(|cx| {
            let mut input = TextareaState::new(window, cx)
                .auto_grow(2, 10)
                .submit_on_enter(true)
                .placeholder("O que vamos criar?");
            input.set_value(draft.text, window, cx);
            input
        });
        window.focus(&input.read(cx).focus_handle(cx), cx);
        let watch = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
            InputEvent::Change => {
                this.keep_draft(cx);
                this.update_slash(cx);
            }
            _ => {}
        });
        let dictation = cx.new(|cx| Dictation::new(window, cx));
        let hear = cx.subscribe_in(&dictation, window, |this, _, Said(text), window, cx| {
            this.input.update(cx, |input, cx| {
                let text = spaced(&input.value(), input.cursor(), text);
                input.insert(text, window, cx);
                input.focus(window, cx);
            });
            this.keep_draft(cx);
        });
        cx.observe_global::<Zoom>(|_, cx| cx.notify()).detach();
        listen(cx, Self::on_event);
        ask(Connections::default(), cx, |this: &mut Self, connections, cx| {
            this.connections = connections;
            this.pick_available();
            cx.notify();
        });
        if exists {
            let id = chat.id.clone();
            ask(GetChat(id.clone()), cx, |this, chat, cx| (this.chat = chat, cx.notify()).1);
            ask(Running, cx, move |this, running, cx| {
                this.running = running.contains(&id);
                cx.notify();
            });
        }
        Self {
            chat,
            exists,
            running: false,
            sending: false,
            connections: Vec::new(),
            input,
            slash: Slash::default(),
            files: draft.files,
            dictation,
            _watch: [watch, hear],
        }
    }

    pub(super) fn keep_draft(&self, cx: &mut Context<Self>) {
        let draft = Draft { text: self.input.read(cx).value().to_string(), files: self.files.clone() };
        cx.default_global::<Drafts>().0.insert(self.chat.id.clone(), draft);
    }

    /// Um chat novo começa com uma IA que existe neste computador.
    fn pick_available(&mut self) {
        let available = |c: &&Connection| c.exe.is_some();
        let current = self.connections.iter().find(|c| c.provider == self.chat.provider);
        if !self.exists
            && !current.as_ref().is_some_and(available)
            && let Some(first) = self.connections.iter().find(available)
        {
            self.chat.provider = first.provider;
        }
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::ChatChanged(chat) if self.exists && chat.id == self.chat.id => self.chat = chat,
            Event::TurnStarted { chat } if chat == self.chat.id => self.running = true,
            Event::TurnEnded { chat, .. } if chat == self.chat.id => self.running = false,
            _ => return,
        }
        cx.notify();
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        let attachments: Vec<String> = self.files.iter().map(|f| f.id.clone()).collect();
        if (text.trim().is_empty() && attachments.is_empty()) || self.sending {
            return;
        }
        if self.running {
            return notify("Espere a resposta terminar, ou pare ela antes.", cx);
        }
        if self.exists {
            // O texto só sai daqui quando a mensagem foi aceita: um erro não apaga o que a pessoa escreveu.
            self.sending = true;
            let request = SendMessage { chat: self.chat.id.clone(), text, attachments };
            let reply = crate::bridge::request(request, cx);
            cx.spawn_in(window, async move |this, cx| {
                let reply = reply.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.sending = false;
                    match reply {
                        Ok(()) => this.clear(window, cx),
                        Err(error) => notify(error.to_string(), cx),
                    }
                });
            })
            .detach();
        } else {
            self.sending = true;
            let new = CreateChat {
                provider: self.chat.provider,
                model: self.chat.model.clone(),
                mode: self.chat.mode,
                effort: self.chat.effort,
                project_id: self.chat.project_id.clone(),
                ..Default::default()
            };
            ask(new, cx, move |this, chat, cx| {
                this.sending = false;
                cx.default_global::<Drafts>().0.remove("");
                tell(SendMessage { chat: chat.id.clone(), text, attachments }, cx);
                nav::replace(Route::Chat { chat: Some(chat.id), project: None }, cx);
            });
        }
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.default_global::<Drafts>().0.remove(&self.chat.id);
        self.files.clear();
        self.input.update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    /// Muda o chat aberto pelo serviço, ou o rascunho aqui mesmo.
    pub(super) fn update(&mut self, change: UpdateChat, cx: &mut Context<Self>) {
        if self.exists {
            tell(UpdateChat { chat: self.chat.id.clone(), ..change }, cx);
            return;
        }
        if let Some(model) = change.model {
            self.chat.model = model;
        }
        if let Some(mode) = change.mode {
            self.chat.mode = mode;
        }
        if let Some(effort) = change.effort {
            self.chat.effort = effort;
        }
        cx.notify();
    }

    pub(super) fn set_provider(&mut self, provider: Provider, cx: &mut Context<Self>) {
        if self.exists {
            tell(SwitchProvider { chat: self.chat.id.clone(), provider }, cx);
            return;
        }
        self.chat.provider = provider;
        self.chat.model.clear();
        cx.notify();
    }

    fn action(&self, cx: &Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let solid = |button: Pressable| button.bg(ink.ink).text_color(ink.paper);
        if self.running {
            let chat = self.chat.id.clone();
            solid(icon_button("stop", IconName::Square, "Parar", cx))
                .on_click(move |_, _, cx| tell(StopChat(chat.clone()), cx))
        } else {
            solid(icon_button("send", IconName::ArrowUp, "Enviar", cx))
                .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))
        }
    }
}

impl Render for Composer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let composer = cx.entity();
        let access = match self.chat.mode {
            Mode::Read => "Consultar · a IA só lê",
            Mode::Ask => "Perguntar antes · a IA pede licença para agir",
            Mode::Edit => "Acesso completo · a IA pode editar arquivos e rodar comandos",
        };
        div().flex().justify_center().px_6().pb_4().child(
            div()
                .w_full()
                .max_w(px(820.))
                .children(self.slash_menu(cx))
                .child(
                    self.slash_keys(div(), cx)
                        .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                            if this.dictation.read(cx).recording() {
                                this.dictation.update(cx, |dictation, cx| dictation.cancel(cx));
                                cx.stop_propagation();
                            }
                        }))
                        .bg(ink.bg)
                        .border_1()
                        .border_color(ink.line)
                        .p_2()
                        .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_color(ink.ink))
                        .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                            this.attach(paths.paths().to_vec(), cx)
                        }))
                        .children(self.staged(cx))
                        .child(zoomed(
                            Textarea::new(&self.input)
                                .on_paste(move |item, _, cx| {
                                    composer.update(cx, |this, cx| this.paste(item, cx))
                                })
                                .accessibility_id("composer")
                                .appearance(false)
                                .bordered(false),
                            cx,
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    icon_button("attach", IconName::Paperclip, "Anexar arquivos", cx)
                                        .on_click(cx.listener(|this, _, _, cx| this.pick_files(cx))),
                                )
                                .child(self.dictation.clone())
                                .child(self.provider_menu(cx))
                                .child(self.model_menu(cx))
                                .child(self.effort_menu(cx))
                                .child(self.mode_menu(cx))
                                .child(div().flex_1())
                                .child(self.action(cx)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .mt_2()
                        .text_color(ink.faint)
                        .child(hud(access))
                        .child(hud("Enter envia · Shift + Enter quebra a linha")),
                ),
        )
    }
}
