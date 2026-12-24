//! A revisão de um rascunho: o original ao lado do que vai ser salvo, e o que fazer com ele.

use gpui_kit::{
    component::input::{Input, Textarea, TextareaState},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::skills::{
    DiscardDrafts, Draft, DraftDetail, DraftStatus, RedoDraft, SaveDrafts, UpdateDraft,
};

use super::{Goto, bits, drafts::Drafts};
use crate::{
    bridge::{ask, notify, tell},
    format::{count, plural},
    kit::{button, button_off, confirm, empty, field, hud, installed_ais, panel, picker, tag},
    theme::{ActiveInk, MONO},
};

impl Drafts {
    fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.detail.as_ref().map(|d| d.text.clone()).unwrap_or_default();
        let editor = cx.new(|cx| {
            let mut editor = TextareaState::new(window, cx);
            editor.set_value(text, window, cx);
            editor
        });
        window.focus(&editor.read(cx).focus_handle(cx), cx);
        self.editor = Some(editor);
        cx.notify();
    }

    fn keep_text(&mut self, cx: &mut Context<Self>) {
        let (Some(editor), Some(draft)) = (&self.editor, self.current()) else { return };
        let text = editor.read(cx).value().to_string();
        let change = UpdateDraft { id: draft.id.clone(), text: Some(text), ..Default::default() };
        ask(change, cx, |this, _, cx| {
            this.editor = None;
            this.load(cx);
        });
    }

    /// Salva todos os prontos. Quem já existe é trocado, depois de a pessoa concordar.
    fn save_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ready = |d: &&Draft| d.status == DraftStatus::Ready;
        let drafts = self.drafts.iter().flatten().filter(ready);
        let ids: Vec<String> = drafts.clone().map(|d| d.id.clone()).collect();
        let taken: Vec<String> = drafts.filter(|d| d.exists).map(|d| format!("/{}", d.name)).collect();
        if taken.is_empty() {
            return Self::save(ids, cx);
        }
        let detail = format!("{} já existe no VeSTA e a versão atual é substituída.", taken.join(", "));
        let view = cx.entity();
        confirm("Substituir o que já existe?", &detail, "Substituir", window, cx, move |cx| {
            view.update(cx, |_, cx| Self::save(ids, cx));
        });
    }

    fn save(ids: Vec<String>, cx: &mut Context<Self>) {
        ask(SaveDrafts { ids, replace: true }, cx, |_, names, cx| {
            notify(plural(names.len(), "skill salva", "skills salvas"), cx);
            cx.emit(Goto::Library(names.first().cloned()));
        });
    }

    fn compare(&self, detail: &DraftDetail, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let column = |label: String, id: &'static str, text: &str| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(hud(label).text_color(ink.muted).truncate())
                .child(div().flex_1().min_h_0().child(bits::source(id, text.to_owned(), cx)))
        };
        let adapted = if detail.draft.compat.is_empty() { "Como veio" } else { "Adaptada" };
        div()
            .size_full()
            .flex()
            .gap_2()
            .child(column("Original".into(), "draft-original", &detail.original))
            .child(column(
                format!("{adapted} · {} tokens", count(detail.draft.tokens)),
                "draft-new",
                &detail.text,
            ))
    }

    /// O que a pessoa precisa saber antes de salvar.
    fn notes(&self, detail: &DraftDetail, cx: &Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let draft = &detail.draft;
        let broken = bits::broken(&draft.compat);
        div()
            .id("draft-notes")
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(96.))
            .overflow_y_scroll()
            .children(draft.changes.iter().map(|c| div().text_sm().child(format!("– {c}"))))
            .when(!broken.is_empty(), |d| {
                d.child(div().text_sm().child(format!("Não funciona em {}.", broken.join("; "))))
            })
            .child(if draft.health.is_empty() {
                div().text_sm().text_color(ink.muted).child("A verificação não achou nada a corrigir.")
            } else {
                bits::health_list(&draft.health, cx)
            })
    }

    fn options(&self, detail: &DraftDetail, cx: &Context<Self>) -> Div {
        let draft = &detail.draft;
        let id = draft.id.clone();
        let view = cx.entity();
        let mode = bits::mode_picker("draft-mode", draft.mode, cx, move |mode, _, cx| {
            let change = UpdateDraft { id: id.clone(), mode: Some(mode), ..Default::default() };
            view.update(cx, |_, cx| ask(change, cx, |this: &mut Self, _, cx| this.load(cx)));
        });
        div().flex().flex_wrap().gap_4().child(field("Quando usar", mode, cx)).when(draft.exists, |d| {
            let input = div().w(px(220.)).child(Input::new(&self.rename).id("draft-name"));
            d.child(field("Já existe. Outro nome? (Enter)", input, cx))
        })
    }

    fn actions(&self, draft: &Draft, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let row = div().flex().flex_wrap().items_center().gap_2().p_3().border_t_1().border_color(ink.border);
        if self.editor.is_some() {
            return row
                .justify_end()
                .child(button("cancel-draft", "Cancelar", false, cx).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.editor = None;
                        cx.notify();
                    },
                )))
                .child(
                    button("use-text", "Usar este texto", true, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.keep_text(cx))),
                );
        }
        let (id, name) = (draft.id.clone(), draft.name.clone());
        let ais = installed_ais(&self.connections);
        let idle = matches!(draft.status, DraftStatus::Ready | DraftStatus::Error) && !ais.is_empty();
        let redo_id = draft.id.clone();
        let view = cx.entity();
        let ai = picker("redo-ai", ais, &self.redo, cx, move |provider, _, cx| {
            view.update(cx, |this, cx| (this.redo = provider, cx.notify()).1);
        });
        let ready = self.drafts.iter().flatten().filter(|d| d.status == DraftStatus::Ready).count();
        let save_label = if ready == 1 { "Salvar".to_owned() } else { format!("Salvar {ready}") };
        row.child(button("discard", "Descartar", false, cx).on_click(move |_, window, cx| {
            let id = id.clone();
            let detail = format!("O rascunho /{name} é apagado. Nada da biblioteca muda.");
            confirm("Descartar o rascunho?", &detail, "Descartar", window, cx, move |cx| {
                tell(DiscardDrafts(vec![id]), cx)
            });
        }))
        .when(draft.status == DraftStatus::Ready, |d| {
            d.child(
                button("edit-draft", "Editar à mão", false, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.edit(window, cx))),
            )
        })
        .when(idle, |d| {
            d.child(ai).child(button("redo", "Refazer com IA", false, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.detail = None;
                    let redo = RedoDraft { id: redo_id.clone(), provider: this.redo, model: String::new() };
                    tell(redo, cx);
                },
            )))
        })
        .child(div().flex_1())
        .child(if ready == 0 {
            button_off("Salvar", cx).into_any_element()
        } else {
            button("save-drafts", save_label, true, cx)
                .on_click(cx.listener(|this, _, window, cx| this.save_ready(window, cx)))
                .into_any_element()
        })
    }

    pub fn review(&self, cx: &Context<Self>) -> AnyElement {
        let ink = cx.ink();
        let Some(draft) = self.current() else { return div().into_any_element() };
        let body = match (draft.status, &self.detail) {
            (DraftStatus::Error, _) => crate::kit::warning(draft.error.clone(), cx).into_any_element(),
            (DraftStatus::Ready, Some(detail)) => div()
                .size_full()
                .flex()
                .flex_col()
                .gap_3()
                .child(div().flex_1().min_h_0().child(match &self.editor {
                    Some(editor) => {
                        Textarea::new(editor).h_full().accessibility_id("draft-text").into_any_element()
                    }
                    None => self.compare(detail, cx).into_any_element(),
                }))
                .child(self.notes(detail, cx))
                .child(self.options(detail, cx))
                .into_any_element(),
            (DraftStatus::Ready, None) => div().into_any_element(),
            _ => empty(
                "A IA está lendo esta skill",
                "Pode sair desta tela: o trabalho continua e ela fica aqui esperando.",
                cx,
            )
            .size_full()
            .into_any_element(),
        };
        panel(cx)
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(ink.border)
                    .child(
                        div()
                            .font_family(MONO)
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink.ink)
                            .child(format!("/{}", draft.name)),
                    )
                    .when(draft.exists, |d| d.child(tag("substitui a do VeSTA", true, cx)))
                    .when(draft.has_scripts, |d| d.child(tag("tem scripts", false, cx)))
                    .child(div().flex_1())
                    .child(hud(&draft.source.label).truncate().text_color(ink.faint)),
            )
            .child(div().flex_1().min_h_0().p_3().child(body))
            .child(self.actions(draft, cx))
            .into_any_element()
    }
}
