//! A barra de busca e filtros, e a linha de cada nota.

use gpui_kit::{TestSupportExt, assets::IconName, component::input::Input, prelude::FluentBuilder, *};
use vesta_contract::memory::Note;

use super::{
    notes::{Kind, NotesView, Place},
    reader,
};
use crate::{
    format::when,
    kit::{button, hud, icon, picker, segmented, tag},
    theme::ActiveInk,
};

const ROW: f32 = 84.;

impl NotesView {
    pub fn row(&self, note: &Note, cx: &Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let active = self.selected.as_ref() == Some(&note.id) && self.editor.is_none();
        let id = note.id.clone();
        let snippet: String = note.body.chars().filter(|c| !"#*`".contains(*c)).take(160).collect();
        div()
            .id(SharedString::from(format!("note-{}", note.id)))
            .role(Role::Button)
            .aria_label(note.title.clone())
            .test_support()
            .h(px(ROW))
            .w_full()
            .px_3()
            .py_2()
            .cursor_pointer()
            .border_b_1()
            .border_l_4()
            .border_color(ink.border)
            .when(active, |d| d.bg(ink.hover).border_color(ink.ink))
            .hover(|s| s.bg(ink.hover))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(tag(reader::kind_name(note), false, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(hud(self.project_name(note)).text_color(ink.faint)),
                    )
                    .child(hud(when(note.updated_at.max(note.created_at))).text_color(ink.faint)),
            )
            .child(
                div()
                    .mt_1()
                    .truncate()
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink.ink)
                    .child(note.title.clone()),
            )
            .child(div().truncate().text_sm().text_color(ink.muted).child(snippet.replace('\n', " ")))
            .on_click(cx.listener(move |this, _, _, cx| this.open(id.clone(), cx)))
    }

    pub fn toolbar(&self, cx: &Context<Self>) -> impl IntoElement {
        let kinds = [
            (Kind::All, "Tudo"),
            (Kind::Notes, "Notas"),
            (Kind::Insights, "Aprendizados"),
            (Kind::Chats, "Conversas"),
            (Kind::Preferences, "Preferências"),
        ];
        let this = cx.entity();
        let kinds = segmented("note-kind", &kinds, self.kind, cx, move |kind, _, cx| {
            this.update(cx, |this, cx| (this.kind = kind, cx.notify()).1);
        });
        let places: Vec<(Place, SharedString)> =
            [(Place::All, "Todos os projetos".into()), (Place::Personal, "Espaço pessoal".into())]
                .into_iter()
                .chain(self.projects.iter().map(|p| (Place::Project(p.id.clone()), p.name.clone().into())))
                .collect();
        let this = cx.entity();
        let places = picker("note-project", places, &self.place, cx, move |place, _, cx| {
            this.update(cx, |this, cx| {
                (this.place, this.notes, this.selected) = (place, None, None);
                this.load(cx);
                cx.notify();
            });
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .mb_3()
            .child(div().flex().flex_wrap().justify_between().gap_2().child(kinds).child(places))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.search).id("note-search").prefix(icon(IconName::Search))),
                    )
                    .child(
                        button("new-note", "Nova nota", true, cx)
                            .on_click(cx.listener(|this, _, window, cx| this.write(None, window, cx))),
                    ),
            )
    }
}
