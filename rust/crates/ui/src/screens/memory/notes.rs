//! As notas: a lista com filtro e busca à esquerda; ler, escrever ou o resultado da busca à direita.

use gpui_kit::{
    component::input::{InputEvent, InputState},
    *,
};
use vesta_contract::{
    Event,
    event::Domain,
    memory::{Note, NoteKind, Notes, SearchMemory},
    project::{Project, Projects},
};

use super::{
    editor::{Closed, Editor},
    reader,
    results::{self, Hit},
};
use crate::{
    bridge::{ask, listen},
    kit::{empty, hud, panel},
};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    All,
    Notes,
    Insights,
    Chats,
    Preferences,
}

impl Kind {
    fn shows(self, kind: NoteKind) -> bool {
        match self {
            Self::All => true,
            Self::Notes => kind == NoteKind::Note,
            Self::Insights => kind == NoteKind::Insight,
            Self::Chats => kind == NoteKind::Session,
            Self::Preferences => kind == NoteKind::Preference,
        }
    }
}

/// Qual projeto a lista mostra.
#[derive(Clone, PartialEq)]
pub enum Place {
    All,
    Personal,
    Project(String),
}

impl Place {
    fn filter(&self) -> Option<Option<String>> {
        match self {
            Self::All => None,
            Self::Personal => Some(None),
            Self::Project(id) => Some(Some(id.clone())),
        }
    }
}

pub struct NotesView {
    pub notes: Option<Vec<Note>>,
    pub projects: Vec<Project>,
    pub place: Place,
    pub kind: Kind,
    pub search: Entity<InputState>,
    /// O que o servidor achou; `None` sem busca aberta.
    found: Option<Vec<Hit>>,
    pub selected: Option<String>,
    pub editor: Option<(Entity<Editor>, Subscription)>,
    _watch: Subscription,
}

impl NotesView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Buscar na memória (Enter)"));
        let watch = cx.subscribe(&search, |this: &mut Self, search, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                if search.read(cx).value().trim().is_empty() {
                    this.found = None;
                }
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.search_server(cx),
            _ => {}
        });
        listen(cx, |this, event, cx| match event {
            Event::Changed(Domain::Memory) => this.load(cx),
            Event::Changed(Domain::Projects) => this.load_projects(cx),
            _ => {}
        });
        let mut this = Self {
            notes: None,
            projects: Vec::new(),
            place: Place::All,
            kind: Kind::All,
            search,
            found: None,
            selected: None,
            editor: None,
            _watch: watch,
        };
        this.load(cx);
        this.load_projects(cx);
        this
    }

    pub fn load(&mut self, cx: &mut Context<Self>) {
        let place = self.place.clone();
        ask(Notes { project: place.filter() }, cx, move |this: &mut Self, notes, cx| {
            // A resposta de um filtro que já saiu não vale.
            if this.place == place {
                this.notes = Some(notes);
                cx.notify();
            }
        });
    }

    fn load_projects(&mut self, cx: &mut Context<Self>) {
        ask(Projects, cx, |this, projects, cx| (this.projects = projects, cx.notify()).1);
    }

    fn search_server(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().trim().to_owned();
        if query.is_empty() {
            return;
        }
        let project = self.place.filter().flatten();
        ask(SearchMemory { query, project }, cx, |this, raw, cx| {
            this.found = Some(results::hits(&raw));
            this.editor = None;
            cx.notify();
        });
    }

    fn visible(&self, cx: &App) -> Vec<usize> {
        let needle = self.search.read(cx).value().trim().to_lowercase();
        let notes = self.notes.iter().flatten().enumerate();
        notes
            .filter(|(_, n)| self.kind.shows(n.kind))
            .filter(|(_, n)| {
                n.title.to_lowercase().contains(&needle) || n.body.to_lowercase().contains(&needle)
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub fn project_name(&self, note: &Note) -> String {
        if note.kind == NoteKind::Preference {
            return "Todos os projetos".into();
        }
        match &note.project_id {
            None => "Espaço pessoal".into(),
            Some(id) => {
                let found = self.projects.iter().find(|p| p.id == *id);
                found.map_or_else(|| "Projeto removido".into(), |p| p.name.clone())
            }
        }
    }

    pub fn write(&mut self, note: Option<Note>, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.place.filter().flatten();
        let projects = self.projects.clone();
        let editor = cx.new(|cx| Editor::new(note, project, projects, window, cx));
        let watch = cx.subscribe(&editor, |this, _, event: &Closed, cx| {
            if let Closed::Saved(id) = event {
                this.selected = Some(id.clone());
                this.load(cx);
            }
            this.editor = None;
            cx.notify();
        });
        self.editor = Some((editor, watch));
        self.found = None;
        cx.notify();
    }

    pub fn open(&mut self, id: String, cx: &mut Context<Self>) {
        (self.selected, self.editor, self.found) = (Some(id), None, None);
        cx.notify();
    }

    fn side(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some((editor, _)) = &self.editor {
            return editor.clone().into_any_element();
        }
        if let Some(found) = &self.found {
            let close = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
                this.found = None;
                cx.notify();
            });
            return results::view(found, close, cx);
        }
        let note = self.notes.iter().flatten().find(|n| Some(&n.id) == self.selected.as_ref());
        let Some(note) = note else {
            return empty(
                "Escolha uma nota",
                "Clique numa nota para ler. O que você escrever aqui vale para todas as IAs.",
                cx,
            )
            .size_full()
            .into_any_element();
        };
        let (edit, remove) = (note.clone(), note.clone());
        let edit = cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
            this.write(Some(edit.clone()), window, cx)
        });
        reader::view(note, self.project_name(note), edit, remove, window, cx)
    }
}

impl Render for NotesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let visible = self.visible(cx);
        let list = match &self.notes {
            None => div().p_4().child(hud("Abrindo a memória…")).into_any_element(),
            Some(notes) if visible.is_empty() => {
                let (title, text) = if notes.is_empty() && self.place == Place::All {
                    (
                        "Nada guardado ainda",
                        "Crie uma nota com como você gosta de trabalhar ou uma decisão do projeto.",
                    )
                } else {
                    ("Nada encontrado", "Troque o filtro ou aperte Enter para procurar no servidor.")
                };
                empty(title, text, cx).size_full().into_any_element()
            }
            Some(_) => uniform_list(
                "notes",
                visible.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    let notes = this.notes.as_deref().unwrap_or_default();
                    let shown = visible[range].iter().filter_map(|&i| notes.get(i));
                    shown.map(|n| this.row(n, cx).into_any_element()).collect::<Vec<_>>()
                }),
            )
            .size_full()
            .into_any_element(),
        };
        div().size_full().flex().flex_col().child(self.toolbar(cx)).child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .gap_3()
                .child(panel(cx).w(relative(0.44)).flex_none().h_full().child(list))
                .child(div().flex_1().min_w_0().h_full().child(self.side(window, cx))),
        )
    }
}
