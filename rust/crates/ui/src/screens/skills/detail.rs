//! Uma skill aberta: o resumo, o texto (ler e editar), o original e os arquivos de apoio.

use gpui_kit::{
    TestSupportExt,
    component::input::{Textarea, TextareaState},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    refine::Target,
    skills::{DeleteSkill, Finding, ReadSkill, ReadSkillFile, SkillDetail, SkillHealth, UpdateSkill},
};

use super::{Goto, bits};
use crate::{
    bridge::{ask, tell},
    format::{count, plural, when},
    kit::{button, confirm, hud, panel, section, segmented},
    nav::{self, Route},
    theme::{ActiveInk, MONO},
};

#[derive(Clone, Copy, PartialEq)]
enum View {
    About,
    Text,
    Original,
}

pub struct SkillView {
    pub name: String,
    skill: Option<SkillDetail>,
    health: Vec<Finding>,
    view: View,
    /// Um arquivo de apoio aberto: caminho e texto.
    file: Option<(String, String)>,
    editor: Option<Entity<TextareaState>>,
}

impl EventEmitter<Goto> for SkillView {}

impl SkillView {
    pub fn new(name: String, cx: &mut Context<Self>) -> Self {
        let mut this =
            Self { name, skill: None, health: Vec::new(), view: View::About, file: None, editor: None };
        this.reload(cx);
        this
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        ask(ReadSkill(self.name.clone()), cx, |this: &mut Self, skill, cx| {
            this.skill = Some(skill);
            cx.notify();
        });
        ask(SkillHealth(self.name.clone()), cx, |this: &mut Self, health, cx| {
            this.health = health;
            cx.notify();
        });
    }

    fn read_file(&mut self, path: String, cx: &mut Context<Self>) {
        ask(ReadSkillFile { name: self.name.clone(), path: path.clone() }, cx, |this, text, cx| {
            this.file = Some((path, text));
            cx.notify();
        });
    }

    fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.skill.as_ref().map(|s| s.text.clone()).unwrap_or_default();
        let editor = cx.new(|cx| {
            let mut editor = TextareaState::new(window, cx);
            editor.set_value(text, window, cx);
            editor
        });
        window.focus(&editor.read(cx).focus_handle(cx), cx);
        (self.editor, self.view) = (Some(editor), View::Text);
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else { return };
        let text = editor.read(cx).value().to_string();
        let change = UpdateSkill { name: self.name.clone(), text: Some(text), ..Default::default() };
        ask(change, cx, |this, _, cx| {
            this.editor = None;
            this.reload(cx);
            cx.notify();
        });
    }

    fn about(&self, skill: &SkillDetail, cx: &Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let meta = &skill.meta;
        let name = self.name.clone();
        let mode = bits::mode_picker("skill-mode", meta.mode, cx, move |mode, _, cx| {
            tell(UpdateSkill { name: name.clone(), mode: Some(mode), ..Default::default() }, cx)
        });
        let used = match meta.uses {
            0 => "Ainda não foi usada.".into(),
            n => format!(
                "Usada {}, a última em {}.",
                plural(n as usize, "vez", "vezes"),
                when(meta.last_used_at)
            ),
        };
        let broken = bits::broken(&meta.compat);
        let compat = if broken.is_empty() {
            "Funciona em todas as IAs.".into()
        } else {
            format!("Não funciona em {}.", broken.join("; "))
        };
        let files = skill.files.iter().enumerate().map(|(i, file)| {
            let path = file.path.clone();
            let script = if file.script { " · script" } else { "" };
            div()
                .id(("skill-file", i))
                .role(Role::Button)
                .aria_label(file.path.clone())
                .test_support()
                .px_1()
                .cursor_pointer()
                .font_family(MONO)
                .text_sm()
                .hover(|s| s.bg(ink.hover).text_color(ink.ink))
                .child(format!("{}{script}", file.path))
                .on_click(cx.listener(move |this, _, _, cx| this.read_file(path.clone(), cx)))
        });
        div()
            .id("skill-about")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().child(meta.description.clone()))
            .child(
                div().flex().flex_col().gap_1().child(hud("Quando usar").text_color(ink.muted)).child(mode),
            )
            .child(
                div().text_sm().text_color(ink.muted).child(format!(
                    "{used} Custa cerca de {} tokens quando usada. {compat}",
                    count(meta.tokens)
                )),
            )
            .child(section("Verificação", cx))
            .child(if self.health.is_empty() {
                div().text_sm().text_color(ink.muted).child("Nada a corrigir.")
            } else {
                bits::health_list(&self.health, cx)
            })
            .when(!meta.changes.is_empty(), |d| {
                d.child(section("O que a IA mudou", cx))
                    .children(meta.changes.iter().map(|c| div().text_sm().child(format!("– {c}"))))
            })
            .when(!skill.files.is_empty(), |d| {
                d.child(section("Arquivos de apoio", cx)).child(div().children(files.collect::<Vec<_>>()))
            })
    }

    fn actions(&self, skill: &SkillDetail, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let row = div().flex().flex_wrap().gap_2().p_3().border_t_1().border_color(ink.border);
        if self.editor.is_some() {
            return row
                .justify_end()
                .child(button("cancel-skill", "Cancelar", false, cx).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.editor = None;
                        cx.notify();
                    },
                )))
                .child(
                    button("save-skill", "Salvar texto", true, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                );
        }
        let name = self.name.clone();
        let refine = Route::Refine(Target::skill(&self.name));
        // Em tinta cheia quando há uma proposta esperando o sim.
        let waiting = skill.meta.proposal.is_some();
        let url = (skill.meta.source.kind == "github" && !skill.meta.source.url.is_empty())
            .then(|| skill.meta.source.url.clone());
        row.child(
            button("edit-skill", "Editar texto", false, cx)
                .on_click(cx.listener(|this, _, window, cx| this.edit(window, cx))),
        )
        .child(
            button("refine-skill", "Refinar", waiting, cx)
                .on_click(move |_, _, cx| nav::go(refine.clone(), cx)),
        )
        .children(url.map(|url| {
            button("update-skill", "Atualizar do GitHub", false, cx)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Goto::Github(url.clone()))))
        }))
        .child(div().flex_1())
        .child(button("delete-skill", "Excluir", false, cx).on_click(move |_, window, cx| {
            let name = name.clone();
            let title = format!("Excluir a skill /{name}?");
            confirm(
                &title,
                "Ela sai do VeSTA com os arquivos dela. Não dá para desfazer.",
                "Excluir",
                window,
                cx,
                move |cx| tell(DeleteSkill(name), cx),
            );
        }))
    }
}

impl Render for SkillView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let Some(skill) = &self.skill else { return panel(cx).size_full().into_any_element() };
        let mut views = vec![(View::About, "Resumo"), (View::Text, "Texto")];
        if skill.original.is_some() {
            views.push((View::Original, "Original"));
        }
        let this = cx.entity();
        let views = segmented("skill-view", &views, self.view, cx, move |view, _, cx| {
            this.update(cx, |this, cx| {
                (this.view, this.file, this.editor) = (view, None, None);
                cx.notify();
            });
        });
        let body = if let Some(editor) = &self.editor {
            Textarea::new(editor).h_full().accessibility_id("skill-text").into_any_element()
        } else if let Some((path, text)) = &self.file {
            div()
                .size_full()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(hud(path).text_color(ink.muted))
                        .child(button("close-file", "Voltar", false, cx).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.file = None;
                                cx.notify();
                            },
                        ))),
                )
                .child(div().flex_1().min_h_0().child(bits::source("skill-file-text", text.clone(), cx)))
                .into_any_element()
        } else {
            match self.view {
                View::About => self.about(skill, cx).into_any_element(),
                View::Text => bits::source("skill-source", skill.text.clone(), cx).into_any_element(),
                View::Original => {
                    let text = skill.original.clone().unwrap_or_default();
                    bits::source("skill-original", text, cx).into_any_element()
                }
            }
        };
        panel(cx)
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(ink.border)
                    .child(
                        div()
                            .text_size(rems(1.3))
                            .font_family(MONO)
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink.ink)
                            .child(format!("/{}", self.name)),
                    )
                    .child(div().flex().child(views)),
            )
            .child(div().flex_1().min_h_0().p_4().child(body))
            .child(self.actions(skill, cx))
            .into_any_element()
    }
}
