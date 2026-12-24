//! Escrever uma nota nova ou mudar uma que existe.

use gpui_kit::{
    component::input::{Input, InputState, Textarea, TextareaState},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    memory::{Note, NoteKind, SaveNote},
    project::Project,
};

use crate::{
    bridge::{notify, request},
    kit::{button, button_off, field, panel, picker, section, segmented},
};

pub enum Closed {
    Saved(String),
    Cancelled,
}
impl EventEmitter<Closed> for Editor {}

pub struct Editor {
    id: Option<String>,
    kind: NoteKind,
    project: Option<String>,
    projects: Vec<Project>,
    title: Entity<InputState>,
    body: Entity<TextareaState>,
    saving: bool,
}

impl Editor {
    pub fn new(
        note: Option<Note>,
        project: Option<String>,
        projects: Vec<Project>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let id = note.as_ref().map(|n| n.id.clone());
        let note = note.unwrap_or(Note { project_id: project, ..Default::default() });
        let title =
            cx.new(|cx| InputState::new(window, cx).placeholder("Título").default_value(note.title.clone()));
        let body = cx.new(|cx| {
            let mut body = TextareaState::new(window, cx).placeholder("O que as IAs precisam lembrar?");
            body.set_value(note.body.clone(), window, cx);
            body
        });
        window.focus(&title.read(cx).focus_handle(cx), cx);
        Self { id, kind: note.kind, project: note.project_id, projects, title, body, saving: false }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let title = self.title.read(cx).value().trim().to_owned();
        let body = self.body.read(cx).value().to_string();
        let note = SaveNote {
            id: self.id.clone(),
            kind: self.kind,
            project: self.project.clone().filter(|_| self.kind != NoteKind::Preference),
            title,
            body,
        };
        self.saving = true;
        cx.notify();
        let reply = request(note, cx);
        cx.spawn(async move |this, cx| {
            let reply = reply.await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                match reply {
                    Ok(note) => cx.emit(Closed::Saved(note.id)),
                    // O texto continua na tela para a pessoa tentar de novo.
                    Err(error) => notify(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Onde a nota vale. Só dá para escolher ao criar.
    fn place(&self, cx: &Context<Self>) -> Div {
        let this = cx.entity();
        let kinds = [(NoteKind::Note, "Nota"), (NoteKind::Preference, "Preferência")];
        let kinds = segmented("new-kind", &kinds, self.kind, cx, move |kind, _, cx| {
            this.update(cx, |this, cx| (this.kind = kind, cx.notify()).1);
        });
        let places: Vec<(Option<String>, SharedString)> = std::iter::once((None, "Espaço pessoal".into()))
            .chain(self.projects.iter().map(|p| (Some(p.id.clone()), p.name.clone().into())))
            .collect();
        let this = cx.entity();
        let places = picker("new-project", places, &self.project, cx, move |project, _, cx| {
            this.update(cx, |this, cx| (this.project = project, cx.notify()).1);
        });
        div()
            .flex()
            .flex_wrap()
            .gap_4()
            .child(field("Tipo", kinds, cx))
            .when(self.kind == NoteKind::Note, |d| d.child(field("Projeto", places, cx)))
            .when(self.kind == NoteKind::Preference, |d| {
                d.child(field("Vale para", div().py_1().child("Todos os projetos"), cx))
            })
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let heading = if self.id.is_some() { "Editar nota" } else { "Nova nota" };
        let save = if self.saving {
            button_off("Salvando…", cx).into_any_element()
        } else {
            button("save-note", "Salvar", true, cx)
                .on_click(cx.listener(|this, _, _, cx| this.save(cx)))
                .into_any_element()
        };
        panel(cx)
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .child(section(heading, cx))
            .when(self.id.is_none(), |d| d.child(self.place(cx)))
            .child(Input::new(&self.title).id("note-title"))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(Textarea::new(&self.body).h_full().accessibility_id("note-body")),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        button("cancel-note", "Cancelar", false, cx)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed::Cancelled))),
                    )
                    .child(save),
            )
    }
}
