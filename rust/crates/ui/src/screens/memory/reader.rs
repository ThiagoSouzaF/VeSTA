//! Uma nota aberta para ler.

use gpui_kit::{
    component::{
        ActiveTheme,
        text::{TextView, TextViewStyle},
    },
    *,
};
use vesta_contract::memory::{DeleteNote, Note, NoteKind};

use crate::{
    bridge::tell,
    format::moment,
    kit::{button, confirm, hud, panel, tag},
    theme::ActiveInk,
};

/// O tipo como a pessoa entende. Os aprendizados dizem o que são pelo caminho da página.
pub fn kind_name(note: &Note) -> &'static str {
    match note.kind {
        NoteKind::Preference => "Preferência",
        NoteKind::Session => "Conversa",
        NoteKind::Note => "Nota",
        NoteKind::Insight if note.path.starts_with("_rules/") => "Regra",
        NoteKind::Insight if note.path.starts_with("gotchas/") => "Armadilha",
        NoteKind::Insight if note.path.starts_with("decisions/") => "Decisão",
        NoteKind::Insight => "Aprendizado",
    }
}

pub fn view(
    note: &Note,
    project: String,
    edit: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    remove: Note,
    _: &mut Window,
    cx: &App,
) -> AnyElement {
    let ink = cx.ink();
    let style = TextViewStyle { is_dark: cx.theme().is_dark(), ..Default::default() };
    let body = TextView::markdown(SharedString::from(format!("note-body-{}", note.id)), note.body.clone())
        .style(style)
        .selectable(true);
    panel(cx)
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .p_4()
                .border_b_1()
                .border_color(ink.border)
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(tag(kind_name(note), true, cx))
                        .child(hud(project).text_color(ink.muted))
                        .child(div().flex_1())
                        .child(hud(moment(note.updated_at.max(note.created_at))).text_color(ink.faint)),
                )
                .child(
                    div()
                        .text_size(rems(1.4))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink.ink)
                        .child(note.title.clone()),
                ),
        )
        .child(div().id("note-read").flex_1().min_h_0().overflow_y_scroll().p_4().child(body))
        .child(
            div()
                .flex()
                .gap_2()
                .p_3()
                .border_t_1()
                .border_color(ink.border)
                .child(button("edit-note", "Editar", false, cx).on_click(edit))
                .child(div().flex_1())
                .child(button("delete-note", "Excluir", false, cx).on_click(move |_, window, cx| {
                    let id = remove.id.clone();
                    let detail =
                        format!("\"{}\" sai da memória de todas as IAs. Não dá para desfazer.", remove.title);
                    confirm("Excluir esta nota?", &detail, "Excluir", window, cx, move |cx| {
                        tell(DeleteNote(id), cx)
                    });
                })),
        )
        .into_any_element()
}
