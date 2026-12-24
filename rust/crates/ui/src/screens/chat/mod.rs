//! A tela de conversas: a gaveta à esquerda, a conversa no meio e o que a pessoa escreve embaixo.

mod attached;
mod chat_menu;
mod choices;
mod composer;
mod dictation;
mod drawer;
mod files;
mod folders;
mod message;
mod owner;
mod permission;
mod slash;
mod thread;
mod welcome;

use gpui_kit::{
    component::resizable::{ResizableState, h_resizable, resizable_panel},
    *,
};

use composer::Composer;
use drawer::Drawer;
use files::Files;
use thread::Thread;

gpui_kit::actions!(chat, [ToggleFiles]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-e", ToggleFiles, None),
        KeyBinding::new("ctrl-s", files::SaveFile, Some("OpenFile")),
    ]);
}

pub struct ChatScreen {
    chat: Option<String>,
    drawer: Entity<Drawer>,
    thread: Option<Entity<Thread>>,
    composer: Entity<Composer>,
    files: Option<Entity<Files>>,
    split: Entity<ResizableState>,
}

impl ChatScreen {
    pub fn new(
        chat: Option<String>,
        project: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let thread = chat.clone().map(|id| cx.new(|cx| Thread::new(id, cx)));
        let files =
            chat.clone().filter(|_| files::shown(cx)).map(|id| cx.new(|cx| Files::new(id, window, cx)));
        Self {
            chat: chat.clone(),
            files,
            split: cx.new(|_| ResizableState::default()),
            drawer: cx.new(|cx| Drawer::new(chat.clone(), project.clone(), window, cx)),
            composer: cx.new(|cx| Composer::new(chat, project, window, cx)),
            thread,
        }
    }
}

impl ChatScreen {
    fn toggle_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.clone() else { return };
        self.files = files::toggle(cx).then(|| cx.new(|cx| Files::new(chat, window, cx)));
        cx.notify();
    }
}

impl Render for ChatScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match &self.thread {
            Some(thread) => thread.clone().into_any_element(),
            None => welcome::view(&self.composer, cx).into_any_element(),
        };
        let talk = div()
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .child(div().flex_1().min_h_0().child(body))
            .child(self.composer.clone());
        let content = match &self.files {
            None => talk.into_any_element(),
            Some(files) => h_resizable("chat-files")
                .with_state(&self.split)
                .child(resizable_panel().child(talk))
                .child(resizable_panel().size(px(460.)).size_range(px(320.)..px(1000.)).child(files.clone()))
                .into_any_element(),
        };
        div()
            .flex()
            .size_full()
            .on_action(cx.listener(|this, _: &ToggleFiles, window, cx| this.toggle_files(window, cx)))
            .child(self.drawer.clone())
            .child(div().flex_1().min_w_0().h_full().child(content))
    }
}
