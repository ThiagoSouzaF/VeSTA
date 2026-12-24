//! A conversa aberta. Só as mensagens perto da tela ficam desenhadas, e as antigas só são lidas quando a pessoa sobe.

use std::{collections::HashSet, sync::Arc};

use gpui_kit::{
    assets::IconName,
    component::message_scroller::{MessageScroller, MessageScrollerState},
    *,
};
use vesta_contract::{
    Event,
    chat::{
        ChatHead, Following, FollowingChats, GetChat, Message, Messages, Permission, Role as Author,
        TurnStatus,
    },
    event::Domain,
    project::{Project, Projects},
};

use super::{ToggleFiles, message, owner};
use crate::{
    bridge::{ask, listen},
    following,
    kit::{hud, icon_button},
    live,
    theme::ActiveInk,
    zoom::{self, Zoom},
};

const PAGE: usize = 30;

pub struct Thread {
    id: String,
    pub head: Option<ChatHead>,
    project: Option<Project>,
    messages: Vec<Arc<Message>>,
    before: Option<i64>,
    loading: bool,
    /// O que a IA daqui espera em segundo plano.
    following: Option<Following>,
    /// As respostas com a lista de atividades aberta.
    open: HashSet<String>,
    scroller: Entity<MessageScrollerState>,
    _zoom: Subscription,
}

impl Thread {
    pub fn new(id: String, cx: &mut Context<Self>) -> Self {
        // Escuta antes de ler: nada que aconteça no meio se perde.
        listen(cx, Self::on_event);
        ask(GetChat(id.clone()), cx, |this: &mut Self, head, cx| {
            let project = head.project_id.clone();
            this.head = Some(head);
            cx.notify();
            ask(Projects, cx, move |this, projects, cx| {
                this.project = projects.into_iter().find(|p| Some(&p.id) == project.as_ref());
                cx.notify();
            });
        });
        let mut this = Self {
            id,
            head: None,
            project: None,
            messages: Vec::new(),
            before: None,
            loading: false,
            following: None,
            open: HashSet::new(),
            scroller: cx.new(|cx| MessageScrollerState::new(0, cx)),
            _zoom: cx.observe_global::<Zoom>(|this, cx| {
                this.scroller.update(cx, |s, cx| s.remeasure(cx));
                cx.notify();
            }),
        };
        this.load(cx);
        this.load_following(cx);
        this
    }

    fn load_following(&mut self, cx: &mut Context<Self>) {
        ask(FollowingChats, cx, |this, list, cx| {
            this.following = list.into_iter().find(|f| f.chat == this.id);
            cx.notify();
        });
    }

    /// Lê a página mais recente, ou a anterior à mais antiga que já está aqui.
    fn load(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.loading, true) {
            return;
        }
        let request = Messages { chat: self.id.clone(), before: self.before, limit: PAGE };
        ask(request, cx, |this, page, cx| {
            this.loading = false;
            this.before = page.before;
            let known: HashSet<&str> = this.messages.iter().map(|m| m.id.as_str()).collect();
            let older: Vec<_> =
                page.messages.into_iter().filter(|m| !known.contains(m.id.as_str())).collect();
            let count = older.len();
            this.messages.splice(0..0, older);
            this.scroller.update(cx, |s, cx| s.prepend(count, cx));
            cx.notify();
        });
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        if let Some((chat, message)) = live::target(&event) {
            if chat == self.id {
                let message = message.to_owned();
                self.change(&message, |m| live::apply(m, event), cx);
                cx.notify();
            }
            return;
        }
        match event {
            Event::Changed(Domain::Following) => return self.load_following(cx),
            Event::ChatChanged(head) if head.id == self.id => self.head = Some(head),
            Event::Message { chat, message } if chat == self.id => self.put(message, cx),
            Event::Permission(permission) if permission.chat_id == self.id => {
                self.put_permission(permission, cx)
            }
            _ => return,
        }
        cx.notify();
    }

    fn put(&mut self, message: Arc<Message>, cx: &mut Context<Self>) {
        match self.messages.iter().position(|m| m.id == message.id) {
            Some(at) => {
                self.messages[at] = message;
                self.remeasure(at, cx);
            }
            None => {
                let mine = message.role == Author::User;
                self.messages.push(message);
                self.scroller.update(cx, |s, cx| {
                    s.append(1, cx);
                    // Quem acabou de escrever quer ver a própria mensagem, mesmo se estava lendo lá em cima.
                    if mine {
                        s.scroll_to_end(cx);
                    }
                });
            }
        }
    }

    fn change(&mut self, id: &str, change: impl FnOnce(&mut Message), cx: &mut Context<Self>) {
        // Quase sempre é a última.
        if let Some(at) = self.messages.iter().rposition(|m| m.id == id) {
            change(Arc::make_mut(&mut self.messages[at]));
            self.remeasure(at, cx);
        }
    }

    fn put_permission(&mut self, permission: Permission, cx: &mut Context<Self>) {
        let has = |m: &Arc<Message>| m.permissions.iter().any(|p| p.id == permission.id);
        let running = |m: &Arc<Message>| m.status == TurnStatus::Running;
        let owner = self.messages.iter().rposition(has).or_else(|| self.messages.iter().rposition(running));
        let Some(at) = owner else { return };
        let list = &mut Arc::make_mut(&mut self.messages[at]).permissions;
        match list.iter_mut().find(|p| p.id == permission.id) {
            Some(old) => *old = permission,
            None => list.push(permission),
        }
        self.remeasure(at, cx);
    }

    fn remeasure(&self, at: usize, cx: &mut Context<Self>) {
        self.scroller.update(cx, |s, cx| s.remeasure_items(at..at + 1, cx));
    }

    pub fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.open.remove(id) {
            self.open.insert(id.to_owned());
        }
        if let Some(at) = self.messages.iter().position(|m| m.id == id) {
            self.remeasure(at, cx);
        }
        cx.notify();
    }

    fn heading(&self, cx: &App) -> impl IntoElement {
        let ink = cx.ink();
        let title = self.head.as_ref().map(|h| h.title.clone()).unwrap_or_default();
        let place = self.project.as_ref().map_or("Espaço pessoal", |p| &p.name);
        div()
            .flex()
            .flex_col()
            .justify_center()
            .relative()
            .h(px(56.))
            .pl_5()
            .pr(px(230.))
            .border_b_1()
            .border_color(ink.border)
            .bg(ink.bg)
            .child(div().truncate().font_weight(FontWeight::BOLD).text_color(ink.ink).child(title))
            .child(hud(place).truncate().text_color(ink.faint))
            .child(zoom::control(cx).absolute().right(px(118.)).top(px(12.)))
            .child(
                icon_button("files", IconName::FolderTree, "Arquivos do projeto (Ctrl+Shift+E)", cx)
                    .absolute()
                    .right(px(84.))
                    .top(px(12.))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleFiles), cx)),
            )
    }
}

impl Render for Thread {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let rows = MessageScroller::new("messages", self.scroller.clone(), move |at, _, cx| {
            let thread = this.read(cx);
            let Some(message) = thread.messages.get(at).cloned() else { return div().into_any_element() };
            let (chat, open) = (thread.id.clone(), thread.open.contains(&message.id));
            // A primeira mensagem está chegando na tela: hora de buscar as anteriores.
            if at == 0 && thread.before.is_some() && !thread.loading {
                let this = this.clone();
                cx.defer(move |cx| this.update(cx, |this, cx| this.load(cx)));
            }
            message::row(&chat, &message, open, &this, cx)
        })
        .with_jump_button_label("Ir para o fim");
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.heading(cx))
            .children(self.head.as_ref().and_then(|head| owner::bar(head, cx)))
            .child(div().relative().flex_1().min_h_0().child(rows).child(zoom::wheel()))
            .children(self.following.as_ref().map(|f| div().px_6().pb_3().child(following::bar(f, cx))))
    }
}
