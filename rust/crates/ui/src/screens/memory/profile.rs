//! O perfil: como a pessoa gosta de trabalhar, separado por assunto. Vale para todas as IAs e projetos.

use gpui_kit::{
    TestSupportExt,
    assets::IconName,
    component::input::{Textarea, TextareaState},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    Event,
    ai::Provider,
    event::Domain,
    memory::{DeleteProfile, Profile, ProfileEntry, SaveProfile},
};

use crate::{
    bridge::{ask, listen, notify, request, tell},
    format::when,
    kit::{button, confirm, empty, hud, icon_button, panel, picker, section, warning},
    theme::ActiveInk,
};

const CATEGORIES: [(&str, &str); 8] = [
    ("preferences", "Preferências"),
    ("habits", "Hábitos"),
    ("workflow", "Fluxo de trabalho"),
    ("style", "Estilo"),
    ("stack", "Linguagens e bibliotecas"),
    ("architecture", "Arquitetura"),
    ("testing", "Testes"),
    ("tools", "Ferramentas"),
];

fn category_name(id: &str) -> String {
    let found = CATEGORIES.iter().find(|c| c.0 == id);
    found.map_or_else(|| id.to_owned(), |c| c.1.to_owned())
}

fn origin(entry: &ProfileEntry) -> String {
    let Some(origin) = &entry.origin else { return "Aprendida pelo servidor de memória".into() };
    let who = match origin.provider.as_str() {
        "user" => "Escrita por você".to_owned(),
        id => Provider::ALL.iter().find(|p| p.id() == id).map_or(id, |p| p.name()).to_owned(),
    };
    let chat = if origin.provider == "user" || origin.chat_title.is_empty() {
        String::new()
    } else {
        format!(" · conversa \"{}\"", origin.chat_title)
    };
    format!("{who}{chat} · {}", when(origin.at))
}

/// Uma linha da lista: o nome de um assunto ou uma preferência dele.
enum Row {
    Category(String),
    Entry(usize),
}

struct Writing {
    /// `None`: uma preferência nova.
    path: Option<String>,
    category: String,
    text: Entity<TextareaState>,
}

pub struct ProfileView {
    entries: Option<Vec<ProfileEntry>>,
    rows: Vec<Row>,
    scroll: ListState,
    error: Option<String>,
    writing: Option<Writing>,
}

impl ProfileView {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        listen(cx, |this, event, cx| {
            if matches!(event, Event::Changed(Domain::Memory)) {
                this.load(cx);
            }
        });
        let mut this = Self {
            entries: None,
            rows: Vec::new(),
            scroll: ListState::new(0, ListAlignment::Top, px(200.)),
            error: None,
            writing: None,
        };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let reply = request(Profile, cx);
        cx.spawn(async move |this, cx| {
            let reply = reply.await;
            let _ = this.update(cx, |this, cx| {
                match reply {
                    Ok(entries) => this.show(entries),
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show(&mut self, mut entries: Vec<ProfileEntry>) {
        entries.sort_by(|a, b| {
            (category_name(&a.category), &a.path).cmp(&(category_name(&b.category), &b.path))
        });
        let mut rows = Vec::new();
        let mut last = None;
        for (i, entry) in entries.iter().enumerate() {
            if last != Some(&entry.category) {
                rows.push(Row::Category(category_name(&entry.category)));
                last = Some(&entry.category);
            }
            rows.push(Row::Entry(i));
        }
        if rows.len() != self.rows.len() {
            self.scroll.reset(rows.len());
        } else {
            self.scroll.remeasure();
        }
        (self.entries, self.rows, self.error) = (Some(entries), rows, None);
    }

    fn write(&mut self, entry: Option<&ProfileEntry>, window: &mut Window, cx: &mut Context<Self>) {
        let statement = entry.map(|e| e.statement.clone()).unwrap_or_default();
        let text = cx.new(|cx| {
            let mut text = TextareaState::new(window, cx)
                .auto_grow(2, 5)
                .placeholder("Ex.: prefiro respostas curtas e em português.");
            text.set_value(statement, window, cx);
            text
        });
        window.focus(&text.read(cx).focus_handle(cx), cx);
        let category = entry.map_or("preferences", |e| e.category.as_str()).to_owned();
        self.writing = Some(Writing { path: entry.map(|e| e.path.clone()), category, text });
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(writing) = &self.writing else { return };
        let subject = writing.path.as_deref().and_then(|p| p.rsplit('/').next()).unwrap_or_default();
        let save = SaveProfile {
            path: writing.path.clone(),
            category: writing.category.clone(),
            subject: subject.trim_end_matches(".md").to_owned(),
            statement: writing.text.read(cx).value().to_string(),
        };
        if save.statement.trim().is_empty() {
            return notify("Escreva a preferência.", cx);
        }
        ask(save, cx, |this, entries, cx| {
            this.writing = None;
            this.show(entries);
            cx.notify();
        });
    }

    fn form(&self, writing: &Writing, cx: &Context<Self>) -> Div {
        let new = writing.path.is_none();
        let this = cx.entity();
        let options = CATEGORIES.iter().map(|&(id, name)| (id.to_owned(), name.into())).collect();
        let categories = picker("profile-category", options, &writing.category, cx, move |id, _, cx| {
            this.update(cx, |this, cx| {
                if let Some(writing) = &mut this.writing {
                    writing.category = id;
                    cx.notify();
                }
            });
        });
        let title = if new { "Nova preferência" } else { "Editar preferência" };
        panel(cx)
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .mb_3()
            .border_color(cx.ink().ink)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section(title, cx))
                    .when(new, |d| d.child(categories)),
            )
            .child(Textarea::new(&writing.text).accessibility_id("profile-text"))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(button("cancel-profile", "Cancelar", false, cx).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.writing = None;
                            cx.notify();
                        },
                    )))
                    .child(
                        button("save-profile", "Salvar", true, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            )
    }

    fn row(&self, row: usize, cx: &Context<Self>) -> AnyElement {
        let ink = cx.ink();
        let entry = match self.rows.get(row) {
            Some(Row::Category(name)) => {
                return div().pt_3().pb_2().child(section(name, cx)).into_any_element();
            }
            Some(Row::Entry(i)) => self.entries.as_ref().and_then(|e| e.get(*i)),
            None => None,
        };
        let Some(entry) = entry else { return div().into_any_element() };
        let (edit, remove) = (entry.clone(), entry.clone());
        let name = entry.statement.chars().take(40).collect::<String>();
        div()
            .pb_2()
            .child(
                panel(cx)
                    .id(SharedString::from(format!("profile-{}", entry.path)))
                    .role(Role::Group)
                    .aria_label(name)
                    .test_support()
                    .flex()
                    .gap_3()
                    .p_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_color(ink.ink).child(entry.statement.clone()))
                            .child(hud(origin(entry)).mt_1().text_color(ink.faint)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .child(
                                icon_button(
                                    ("edit-profile", row),
                                    IconName::Pencil,
                                    "Editar preferência",
                                    cx,
                                )
                                .on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        this.write(Some(&edit), window, cx)
                                    }),
                                ),
                            )
                            .child(
                                icon_button(
                                    ("delete-profile", row),
                                    IconName::Trash,
                                    "Excluir preferência",
                                    cx,
                                )
                                .on_click(move |_, window, cx| {
                                    let path = remove.path.clone();
                                    confirm(
                                        "Excluir esta preferência?",
                                        &remove.statement,
                                        "Excluir",
                                        window,
                                        cx,
                                        move |cx| tell(DeleteProfile(path), cx),
                                    );
                                }),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for ProfileView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let this = cx.entity();
        let body = match &self.entries {
            None if self.error.is_some() => div().into_any_element(),
            None => hud("Lendo o perfil…").into_any_element(),
            Some(entries) if entries.is_empty() => empty(
                "Nada aprendido ainda",
                "Quando você disser como gosta de trabalhar, as IAs anotam aqui. Você também pode escrever.",
                cx,
            )
            .into_any_element(),
            Some(_) => {
                list(self.scroll.clone(), move |row, _, cx| this.update(cx, |this, cx| this.row(row, cx)))
                    .size_full()
                    .into_any_element()
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .mb_3()
                    .child(div().text_color(ink.muted).child("Vale para todas as IAs, em todos os projetos."))
                    .child(
                        button("new-profile", "Nova preferência", true, cx)
                            .on_click(cx.listener(|this, _, window, cx| this.write(None, window, cx))),
                    ),
            )
            .children(self.error.clone().map(|e| warning(e, cx).mb_3()))
            .children(self.writing.as_ref().map(|w| self.form(w, cx)))
            .child(div().flex_1().min_h_0().child(body))
    }
}
