//! A lista das quests, com a situação e o progresso de cada uma.

use gpui_kit::*;
use vesta_contract::{
    Event,
    event::Domain,
    project::{Project, Projects},
    quests::{Quest, Quests},
};

use super::{bits, new};
use crate::{
    bridge::{ask, listen},
    format::{plural, when},
    kit::{button, empty, heading, hud, page, panel, pressable},
    nav::{self, Route},
    theme::ActiveInk,
};

pub struct QuestList {
    /// `None` enquanto não chegam: não dá para dizer que não há nenhuma.
    quests: Option<Vec<Quest>>,
    projects: Vec<Project>,
    /// O formulário de quest nova, no lugar da lista.
    form: Option<(Entity<new::NewForm>, Subscription)>,
}

impl QuestList {
    pub fn new(cx: &mut Context<Self>) -> Self {
        listen(cx, |this: &mut Self, event, cx| {
            if matches!(event, Event::Changed(Domain::Quests)) {
                this.load(cx);
            }
        });
        ask(Projects, cx, |this: &mut Self, projects, cx| (this.projects = projects, cx.notify()).1);
        let mut this = Self { quests: None, projects: Vec::new(), form: None };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        ask(Quests, cx, |this: &mut Self, quests, cx| {
            this.quests = Some(quests);
            cx.notify();
        });
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| new::NewForm::new(window, cx));
        let watch = cx.subscribe(&form, |this: &mut Self, _, _: &new::Cancelled, cx| {
            this.form = None;
            cx.notify();
        });
        self.form = Some((form, watch));
        cx.notify();
    }

    fn row(&self, i: usize, quest: &Quest, cx: &App) -> impl IntoElement {
        let ink = cx.ink();
        let project = self.projects.iter().find(|p| Some(&p.id) == quest.project_id.as_ref());
        let place = project.map_or("Espaço pessoal", |p| p.name.as_str());
        let progress = quest.progress();
        let id = quest.id.clone();
        pressable(("quest", i), quest.title.clone())
            .flex()
            .items_center()
            .gap_4()
            .p_4()
            .bg(ink.panel)
            .border_1()
            .border_color(ink.border)
            .hover(|s| s.border_color(ink.ink).bg(ink.hover))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink.ink)
                            .child(quest.title.clone()),
                    )
                    .child(hud(format!("{place} · {}", when(quest.updated_at))).text_color(ink.muted)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .flex_none()
                    .w(px(230.))
                    .child(bits::progress_bar(progress, cx))
                    .child(div().text_sm().text_color(ink.muted).child(bits::progress_text(progress))),
            )
            .child(div().flex().justify_end().flex_none().w(px(104.)).child(bits::status_tag(quest, cx)))
            .on_click(move |_, _, cx| nav::go(Route::Quests(Some(id.clone())), cx))
    }
}

impl Render for QuestList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = heading(
            3,
            "Quests",
            "Dê uma quest às suas IAs.",
            "Um objetivo, várias IAs: o trabalho vira etapas e uma passa o bastão para a outra.",
            cx,
        );
        let content = div().flex().flex_col().child(header);
        if let Some((form, _)) = &self.form {
            return page("quests-new", content.child(form.clone())).into_any_element();
        }
        let quests = self.quests.as_deref().unwrap_or_default();
        let running = quests.iter().filter(|q| q.status.name() == "rodando").count();
        let mut count = plural(quests.len(), "quest", "quests");
        if running > 0 {
            count += &format!(" · {running} rodando agora");
        }
        let bar = div()
            .flex()
            .items_center()
            .justify_between()
            .mb_4()
            .child(hud(count).text_color(cx.ink().muted))
            .child(
                button("new-quest", "Nova quest", true, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.create(window, cx))),
            );
        let rows: Vec<_> = quests.iter().enumerate().map(|(i, q)| self.row(i, q, cx)).collect();
        let none = (self.quests.is_some() && rows.is_empty()).then(|| {
            empty("Nenhuma quest ainda.", "Clique em Nova quest e descreva o que precisa ficar pronto.", cx)
        });
        let loading = self.quests.is_none().then(|| panel(cx).p_6().child("Carregando…"));
        let list = div().flex().flex_col().gap_2().children(rows).children(none).children(loading);
        page("quests", content.child(bar).child(list)).into_any_element()
    }
}
