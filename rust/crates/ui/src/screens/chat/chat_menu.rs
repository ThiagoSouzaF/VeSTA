//! O que dá para fazer com uma conversa da gaveta: renomear, mover, exportar e excluir.

use gpui_kit::{
    assets::IconName,
    component::{
        input::{Input, InputEvent, InputState},
        menu::{PopupMenu, PopupMenuItem},
    },
    *,
};
use vesta_contract::{
    chat::{ChatHead, DeleteChat, ExportChat, MoveChat, OpenTerminal, UpdateChat},
    project::Project,
};

use super::drawer::Drawer;
use crate::{
    bridge::{ask, notify, tell},
    kit::confirm,
};

/// Um título sendo escrito na própria linha da conversa.
pub struct Renaming {
    pub chat: String,
    input: Entity<InputState>,
    _watch: Subscription,
}

impl Renaming {
    pub fn field(&self) -> impl IntoElement {
        Input::new(&self.input).id("rename-chat")
    }
}

pub fn menu(menu: PopupMenu, chat: &ChatHead, projects: &[Project], drawer: &Entity<Drawer>) -> PopupMenu {
    let with = |run: fn(&mut Drawer, &ChatHead, &mut Window, &mut Context<Drawer>)| {
        let (drawer, chat) = (drawer.clone(), chat.clone());
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            drawer.update(cx, |drawer, cx| run(drawer, &chat, window, cx))
        }
    };
    let places = std::iter::once((None, "Espaço pessoal".to_owned()))
        .chain(projects.iter().map(|p| (Some(p.id.clone()), p.name.clone())))
        .filter(|(id, _)| *id != chat.project_id);
    let menu = menu
        .item(PopupMenuItem::new("Renomear").icon(IconName::Pencil).on_click(with(Drawer::rename)))
        .item(
            PopupMenuItem::new("Continuar no terminal")
                .icon(IconName::Terminal)
                .on_click(with(Drawer::open_terminal)),
        )
        .item(
            PopupMenuItem::new("Exportar em Markdown")
                .icon(IconName::Download)
                .on_click(with(Drawer::export)),
        )
        .separator();
    places
        .fold(menu, |menu, (project, name)| {
            let id = chat.id.clone();
            menu.item(
                PopupMenuItem::new(format!("Mover para {name}")).on_click(move |_, _, cx| {
                    tell(MoveChat { chat: id.clone(), project: project.clone() }, cx)
                }),
            )
        })
        .separator()
        .item(
            PopupMenuItem::new("Excluir conversa")
                .icon(IconName::Trash)
                .on_click(with(Drawer::confirm_delete)),
        )
}

impl Drawer {
    fn open_terminal(&mut self, chat: &ChatHead, _: &mut Window, cx: &mut Context<Self>) {
        tell(OpenTerminal(chat.id.clone()), cx);
    }

    fn rename(&mut self, chat: &ChatHead, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(chat.title.clone()));
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        let watch = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.finish_rename(cx);
            }
        });
        self.renaming = Some(Renaming { chat: chat.id.clone(), input, _watch: watch });
        cx.notify();
    }

    fn finish_rename(&mut self, cx: &mut Context<Self>) {
        let Some(renaming) = self.renaming.take() else { return };
        let title = renaming.input.read(cx).value().trim().to_owned();
        if !title.is_empty() {
            tell(UpdateChat { chat: renaming.chat, title: Some(title), ..Default::default() }, cx);
        }
        cx.notify();
    }

    fn export(&mut self, chat: &ChatHead, _: &mut Window, cx: &mut Context<Self>) {
        let name = chat.title.replace(['<', '>', ':', '"', '/', '\\', '|', '?', '*'], "_") + ".md";
        ask(ExportChat(chat.id.clone()), cx, move |_, text, cx| {
            let folder = dirs().unwrap_or_default();
            let target = cx.prompt_for_new_path(&folder, Some(&name));
            cx.spawn(async move |this, cx| {
                let Ok(Ok(Some(path))) = target.await else { return };
                let saved = cx.background_spawn(async move { std::fs::write(path, text) }).await;
                let _ = this.update(cx, |_, cx| match saved {
                    Ok(()) => notify("Conversa exportada.", cx),
                    Err(error) => notify(format!("Não deu para exportar: {error}"), cx),
                });
            })
            .detach();
        });
    }

    fn confirm_delete(&mut self, chat: &ChatHead, window: &mut Window, cx: &mut Context<Self>) {
        let chat = chat.id.clone();
        let detail = "As mensagens dela serão apagadas. Não dá para desfazer.";
        confirm("Excluir esta conversa?", detail, "Excluir", window, cx, |cx| tell(DeleteChat(chat), cx));
    }
}

fn dirs() -> Option<std::path::PathBuf> {
    std::env::var_os("USERPROFILE").map(|home| std::path::PathBuf::from(home).join("Documents"))
}
