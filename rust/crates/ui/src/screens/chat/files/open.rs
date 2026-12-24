//! O arquivo aberto: ler, editar e salvar sem passar por cima do que mudou no disco.

use gpui_kit::{
    assets::IconName,
    component::{
        input::{Editor, EditorState, InputEvent},
        text::TextView,
    },
    prelude::FluentBuilder,
    *,
};
use vesta_contract::files::{ReadText, TextFile, WriteText, Written};

use crate::{
    bridge::{ask, notify, request},
    kit::{button, hud, icon_button, warning},
    theme::ActiveInk,
};

gpui_kit::actions!(files, [SaveFile]);

pub struct OpenFile {
    chat: String,
    pub path: String,
    editor: Entity<EditorState>,
    file: Option<TextFile>,
    error: Option<SharedString>,
    editing: bool,
    preview: bool,
    /// O disco mudou desde a leitura.
    stale: bool,
    _watch: Subscription,
}

impl OpenFile {
    pub fn new(chat: String, path: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| EditorState::new(window, cx).soft_wrap(false));
        editor.update(cx, |editor, cx| editor.set_readonly(true, cx));
        let watch = cx.subscribe(&editor, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let mut this = Self {
            chat,
            path,
            editor,
            file: None,
            error: None,
            editing: false,
            preview: false,
            stale: false,
            _watch: watch,
        };
        this.read(window, cx);
        this
    }

    pub fn dirty(&self, cx: &App) -> bool {
        self.editing && self.file.as_ref().is_some_and(|f| self.editor.read(cx).value() != f.text)
    }

    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reply = request(ReadText { chat: self.chat.clone(), path: self.path.clone() }, cx);
        cx.spawn_in(window, async move |this, cx| {
            let reply = reply.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match reply {
                    Ok(file) => {
                        this.editor.update(cx, |e, cx| e.set_value(file.text.clone(), window, cx));
                        (this.file, this.error, this.stale) = (Some(file), None, false);
                        this.edit(false, cx);
                    }
                    Err(error) => (this.file, this.error) = (None, Some(error.to_string().into())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A IA pode ter mudado o arquivo: avisa, sem trocar o que a pessoa está lendo ou editando.
    pub fn check(&mut self, cx: &mut Context<Self>) {
        let Some(version) = self.file.as_ref().map(|f| f.version.clone()) else { return };
        let reply = request(ReadText { chat: self.chat.clone(), path: self.path.clone() }, cx);
        cx.spawn(async move |this, cx| {
            // Um erro quer dizer que o arquivo sumiu ou não abre mais: também mudou.
            let same = reply.await.is_ok_and(|now| now.version == version);
            let _ = this.update(cx, |this, cx| {
                this.stale = !same;
                cx.notify();
            });
        })
        .detach();
    }

    fn edit(&mut self, on: bool, cx: &mut Context<Self>) {
        (self.editing, self.preview) = (on, false);
        self.editor.update(cx, |editor, cx| editor.set_readonly(!on, cx));
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if !self.dirty(cx) {
            return;
        }
        let text = self.editor.read(cx).value().to_string();
        let version = self.file.as_ref().map(|f| f.version.clone());
        let write =
            WriteText { chat: self.chat.clone(), path: self.path.clone(), text: text.clone(), version };
        ask(write, cx, move |this, written, cx| match written {
            Written::Saved { version, size } => {
                if let Some(file) = &mut this.file {
                    (file.text, file.version, file.size) = (text, version, size);
                }
                this.stale = false;
                this.edit(false, cx);
                notify("Arquivo salvo.", cx);
            }
            Written::Conflict { .. } => {
                this.stale = true;
                cx.notify();
            }
        });
    }

    fn bar(&self, dirty: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let name = self.path.rsplit('/').next().unwrap_or(&self.path).to_owned();
        let markdown = name.ends_with(".md") || name.ends_with(".markdown");
        let actions = div().flex().flex_none().items_center().gap_2();
        let actions = if self.editing {
            actions
                .when(dirty, |d| {
                    d.child(
                        button("save-file", "Salvar", true, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    )
                })
                .child(
                    button("discard-file", if dirty { "Descartar" } else { "Sair da edição" }, false, cx)
                        .on_click(cx.listener(|this, _, window, cx| this.read(window, cx))),
                )
        } else {
            actions
                .when(markdown, |d| {
                    let (label, symbol) = match self.preview {
                        true => ("Ver o texto", IconName::FileText),
                        false => ("Ver a prévia", IconName::Eye),
                    };
                    d.child(icon_button("preview-file", symbol, label, cx).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.preview = !this.preview;
                            cx.notify();
                        },
                    )))
                })
                .when(self.file.is_some(), |d| {
                    d.child(
                        button("edit-file", "Editar", false, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.edit(true, cx))),
                    )
                })
        };
        div()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .h(px(44.))
            .border_b_1()
            .border_color(ink.border)
            .child(div().min_w_0().truncate().font_weight(FontWeight::BOLD).text_color(ink.ink).child(name))
            .when(dirty, |d| d.child(hud("não salvo").flex_none().text_color(ink.muted)))
            .child(div().flex_1())
            .child(actions)
    }
}

impl Render for OpenFile {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dirty = self.dirty(cx);
        let body = match (&self.file, &self.error) {
            (_, Some(error)) => div().p_3().child(warning(error.clone(), cx)).into_any_element(),
            (Some(file), _) if self.preview => div()
                .id("preview")
                .size_full()
                .overflow_y_scroll()
                .p_4()
                .child(TextView::markdown("preview-text", file.text.clone()).selectable(true))
                .into_any_element(),
            (Some(_), _) => {
                Editor::new(&self.editor).h_full().appearance(false).bordered(false).into_any_element()
            }
            _ => div().into_any_element(),
        };
        let stale = self.stale.then(|| {
            let reload = button("reload-file", "Recarregar", false, cx)
                .on_click(cx.listener(|this, _, window, cx| this.read(window, cx)));
            div()
                .flex()
                .items_center()
                .gap_2()
                .p_2()
                .child(warning("Este arquivo mudou no disco depois que foi aberto.", cx).flex_1())
                .child(reload)
        });
        div()
            .flex()
            .flex_col()
            .size_full()
            .key_context("OpenFile")
            .on_action(cx.listener(|this, _: &SaveFile, _, cx| this.save(cx)))
            .child(self.bar(dirty, cx))
            .children(stale)
            .child(div().flex_1().min_h_0().child(body))
    }
}
