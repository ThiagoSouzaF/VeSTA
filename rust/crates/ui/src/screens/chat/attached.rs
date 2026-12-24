//! Os arquivos de uma mensagem: escolher, colar e arrastar antes de enviar, e abrir depois.

use std::path::PathBuf;

use gpui_kit::{assets::IconName, prelude::FluentBuilder, *};
use vesta_contract::attachments::{
    Attachment, AttachmentKind, DiscardAttachment, MAX_COUNT, OpenAttachment, StageBytes, StagePaths,
};

use super::composer::Composer;
use crate::{
    bridge::{ask, notify, tell},
    format::size,
    kit::{Pressable, hud, icon, icon_button, pressable},
    theme::ActiveInk,
};

impl Composer {
    pub(super) fn pick_files(&mut self, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Anexar".into()),
        };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                let _ = this.update(cx, |this, cx| this.attach(paths, cx));
            }
        })
        .detach();
    }

    pub(super) fn attach(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let paths = paths.into_iter().map(|p| p.to_string_lossy().into_owned()).collect();
        ask(StagePaths(paths), cx, |this, staged, cx| {
            for file in staged.attachments {
                this.add_file(file, cx);
            }
            if !staged.errors.is_empty() {
                notify(staged.errors.join("\n"), cx);
            }
        });
    }

    /// Uma imagem ou arquivos copiados viram anexos; o resto cola como texto. Devolve se cuidou da colagem.
    pub(super) fn paste(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) -> bool {
        let mut taken = false;
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => {
                    let name = format!("imagem-colada.{}", image.format.extension());
                    let request = StageBytes { name, bytes: image.bytes.clone() };
                    ask(request, cx, |this, file, cx| this.add_file(file, cx));
                    taken = true;
                }
                ClipboardEntry::ExternalPaths(paths) => {
                    self.attach(paths.paths().to_vec(), cx);
                    taken = true;
                }
                ClipboardEntry::String(_) => {}
            }
        }
        taken
    }

    fn add_file(&mut self, file: Attachment, cx: &mut Context<Self>) {
        if self.files.len() >= MAX_COUNT {
            tell(DiscardAttachment(file.id), cx);
            return notify(format!("Cabem até {MAX_COUNT} anexos por mensagem."), cx);
        }
        self.files.push(file);
        self.keep_draft(cx);
        cx.notify();
    }

    fn remove_file(&mut self, id: &str, cx: &mut Context<Self>) {
        self.files.retain(|f| f.id != id);
        self.keep_draft(cx);
        tell(DiscardAttachment(id.to_owned()), cx);
        cx.notify();
    }

    /// Os anexos que ainda não foram enviados.
    pub(super) fn staged(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let chips = self.files.iter().map(|file| {
            let id = file.id.clone();
            let remove =
                icon_button(SharedString::from(format!("remove-{id}")), IconName::X, "Tirar anexo", cx)
                    .size(px(20.))
                    .on_click(cx.listener(move |this, _, _, cx| this.remove_file(&id, cx)));
            chip(file, cx).child(remove)
        });
        (!self.files.is_empty()).then(|| div().flex().flex_wrap().gap_2().p_2().children(chips))
    }
}

/// Os anexos de uma mensagem enviada. Clicar abre no programa padrão.
pub fn sent(chat: &str, files: &[Attachment], cx: &App) -> Div {
    let open = |file: &Attachment, element: Pressable| {
        let (chat, id) = (chat.to_owned(), file.id.clone());
        element.on_click(move |_, _, cx| tell(OpenAttachment { chat: chat.clone(), id: id.clone() }, cx))
    };
    let items: Vec<_> = files
        .iter()
        .map(|file| {
            let id = SharedString::from(format!("file-{}", file.id));
            let base = pressable(id, SharedString::from(format!("Abrir {}", file.name)));
            match file.kind {
                AttachmentKind::Image => open(file, base.child(picture(file, cx))),
                AttachmentKind::Document => open(file, base.child(chip(file, cx))),
            }
        })
        .collect();
    div().flex().flex_wrap().justify_end().gap_2().children(items)
}

/// A miniatura, quando existe, evita abrir a imagem inteira.
fn picture(file: &Attachment, cx: &App) -> impl IntoElement {
    let ink = cx.ink();
    let path = PathBuf::from(&file.path);
    let small = path.with_file_name(format!("{}.thumb.png", file.id));
    div()
        .size(px(132.))
        .p(px(3.))
        .bg(ink.panel)
        .border_1()
        .border_color(ink.line)
        .child(img(if file.thumb { small } else { path }).size_full().object_fit(ObjectFit::Cover))
}

fn chip(file: &Attachment, cx: &App) -> Div {
    let ink = cx.ink();
    let image = file.kind == AttachmentKind::Image;
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .max_w(px(260.))
        .bg(ink.panel)
        .border_1()
        .border_color(ink.line)
        .text_color(ink.text)
        .child(icon(if image { IconName::Image } else { IconName::FileText }).text_color(ink.muted))
        .child(div().min_w_0().truncate().text_sm().child(file.name.clone()))
        .when(file.size > 0, |d| d.child(hud(size(file.size)).flex_none().text_color(ink.faint)))
}
