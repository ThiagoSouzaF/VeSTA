//! Os arquivos do projeto ao lado da conversa: a árvore em cima e o arquivo aberto embaixo.

mod open;
mod tree;

use gpui_kit::{
    assets::IconName,
    component::input::{Input, InputEvent, InputState},
    *,
};
use vesta_contract::Event;

use crate::{
    bridge::listen,
    kit::{hud, icon, icon_button},
    theme::ActiveInk,
};
use open::OpenFile;
pub use open::SaveFile;
use tree::Tree;

/// Se a pessoa deixou o painel aberto. Vale para todas as conversas enquanto o app estiver aberto.
#[derive(Default)]
struct Shown(bool);
impl Global for Shown {}

pub fn shown(cx: &mut App) -> bool {
    cx.default_global::<Shown>().0
}

pub fn toggle(cx: &mut App) -> bool {
    let shown = cx.default_global::<Shown>();
    shown.0 = !shown.0;
    shown.0
}

pub struct Files {
    chat: String,
    tree: Tree,
    file: Option<Entity<OpenFile>>,
    filter: Entity<InputState>,
    _watch: Subscription,
}

impl Files {
    pub fn new(chat: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar por nome"));
        let watch = cx.subscribe(&filter, |this, filter, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = filter.read(cx).value().trim().to_owned();
                this.search(text, cx);
            }
        });
        // A IA acabou de responder: os arquivos podem ter mudado.
        listen(cx, |this, event, cx| {
            if matches!(event, Event::TurnEnded { chat, .. } if chat == this.chat) {
                this.refresh(cx);
            }
        });
        let mut this = Self { chat, tree: Tree::default(), file: None, filter, _watch: watch };
        this.load(String::new(), cx);
        this
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.reload(cx);
        if let Some(file) = &self.file {
            file.update(cx, |file, cx| file.check(cx));
        }
    }

    fn open(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.file.as_ref().is_some_and(|f| f.read(cx).path == path) {
            return;
        }
        let show = |this: &mut Self, path: String, window: &mut Window, cx: &mut Context<Self>| {
            let chat = this.chat.clone();
            this.file = Some(cx.new(|cx| OpenFile::new(chat, path, window, cx)));
            cx.notify();
        };
        if !self.file.as_ref().is_some_and(|f| f.read(cx).dirty(cx)) {
            return show(self, path, window, cx);
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            "Descartar as mudanças?",
            Some("O arquivo aberto tem mudanças que não foram salvas."),
            &["Descartar", "Continuar editando"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |this, window, cx| show(this, path, window, cx));
            }
        })
        .detach();
    }
}

impl Render for Files {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .pl_3()
            .pr(px(90.))
            .h(px(56.))
            .border_b_1()
            .border_color(ink.border)
            .child(hud("// Arquivos").text_color(ink.muted).font_weight(FontWeight::BOLD))
            .child(
                icon_button("files-refresh", IconName::RefreshCw, "Atualizar arquivos", cx)
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            );
        let panel = div().flex().flex_col().size_full().bg(ink.panel).child(head);
        if self.tree.no_project() {
            return panel.child(
                div().p_4().text_color(ink.muted).child(
                    "Esta conversa não tem uma pasta de projeto. Abra uma conversa de um projeto para ver e editar os \
                     arquivos dele aqui.",
                ),
            );
        }
        panel
            .child(
                div().p_2().child(Input::new(&self.filter).id("filter-files").prefix(icon(IconName::Search))),
            )
            .child(div().flex_1().min_h(px(120.)).child(self.rows(cx)))
            .children(self.file.clone().map(|file| {
                div().flex_none().h(relative(0.62)).border_t_1().border_color(ink.line).child(file)
            }))
    }
}
