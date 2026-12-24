//! A biblioteca: todas as skills, ligadas ou não, e a que está aberta ao lado.

use std::collections::HashMap;

use gpui_kit::{
    TestSupportExt,
    assets::IconName,
    component::{
        input::{Input, InputEvent, InputState},
        switch::Switch,
    },
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    Event,
    event::Domain,
    skills::{Finding, SkillHealth, SkillMeta, SkillMode, Skills, UpdateSkill},
};

use super::{Goto, bits, detail::SkillView};
use crate::{
    bridge::{ask, listen, tell},
    format::plural,
    kit::{button, empty, hud, icon, panel, segmented, tag},
    theme::{ActiveInk, MONO},
};

const ROW: f32 = 92.;

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    On,
    Off,
}

pub struct Library {
    skills: Option<Vec<SkillMeta>>,
    /// A verificação de cada skill, pedida quando a linha aparece.
    health: HashMap<String, Vec<Finding>>,
    search: Entity<InputState>,
    filter: Filter,
    open: Option<(Entity<SkillView>, Subscription)>,
    /// A skill que deve abrir quando a lista chegar.
    wanted: Option<String>,
    _watch: Subscription,
}

impl EventEmitter<Goto> for Library {}

impl Library {
    pub fn new(wanted: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Buscar skill"));
        let watch = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        listen(cx, |this: &mut Self, event, cx| {
            if matches!(event, Event::Changed(Domain::Skills)) {
                this.health.clear();
                this.load(cx);
                if let Some((view, _)) = &this.open {
                    view.update(cx, |view, cx| view.reload(cx));
                }
            }
        });
        let mut this = Self {
            skills: None,
            health: HashMap::new(),
            search,
            filter: Filter::All,
            open: None,
            wanted,
            _watch: watch,
        };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        ask(Skills, cx, |this, overview, cx| {
            let mut skills = overview.skills;
            skills.sort_by(|a, b| a.name.cmp(&b.name));
            // A skill aberta pode ter sido excluída.
            if let Some((view, _)) = &this.open
                && !skills.iter().any(|s| s.name == view.read(cx).name)
            {
                this.open = None;
            }
            if let Some(name) = this.wanted.take()
                && skills.iter().any(|s| s.name == name)
            {
                this.show(name, cx);
            }
            this.skills = Some(skills);
            cx.notify();
        });
    }

    fn show(&mut self, name: String, cx: &mut Context<Self>) {
        let view = cx.new(|cx| SkillView::new(name, cx));
        let watch = cx.subscribe(&view, |_, _, to: &Goto, cx| {
            if let Goto::Github(url) = to {
                cx.emit(Goto::Github(url.clone()));
            }
        });
        self.open = Some((view, watch));
        cx.notify();
    }

    fn visible(&self, cx: &App) -> Vec<usize> {
        let needle = self.search.read(cx).value().trim().to_lowercase();
        let skills = self.skills.iter().flatten().enumerate();
        skills
            .filter(|(_, s)| match self.filter {
                Filter::All => true,
                Filter::On => s.enabled,
                Filter::Off => !s.enabled,
            })
            .filter(|(_, s)| s.name.contains(&needle) || s.description.to_lowercase().contains(&needle))
            .map(|(i, _)| i)
            .collect()
    }

    fn check(&mut self, name: &str, cx: &mut Context<Self>) {
        if !self.health.contains_key(name) {
            // A entrada vazia já marca que o pedido saiu.
            self.health.insert(name.to_owned(), Vec::new());
            let key = name.to_owned();
            ask(SkillHealth(key.clone()), cx, move |this: &mut Self, found, cx| {
                this.health.insert(key, found);
                cx.notify();
            });
        }
    }

    fn row(&self, skill: &SkillMeta, cx: &Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let active = self.open.as_ref().is_some_and(|(v, _)| v.read(cx).name == skill.name);
        let name = skill.name.clone();
        let toggle = skill.name.clone();
        let health = self.health.get(&skill.name).and_then(|f| bits::health_tag(f, cx));
        let uses = match skill.uses {
            0 => "nunca usada".into(),
            n => plural(n as usize, "uso", "usos"),
        };
        let from = if skill.source.label.is_empty() { "Criada por você" } else { &skill.source.label };
        div()
            .id(SharedString::from(format!("skill-{}", skill.name)))
            .role(Role::Button)
            .aria_label(format!("Abrir {}", skill.name))
            .test_support()
            .flex()
            .gap_3()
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
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_family(MONO)
                            .font_weight(FontWeight::BOLD)
                            .text_color(if skill.enabled { ink.ink } else { ink.faint })
                            .child(format!("/{}", skill.name)),
                    )
                    .child(div().truncate().text_sm().text_color(ink.muted).child(skill.description.clone()))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .mt_1()
                            .overflow_hidden()
                            .children(health)
                            .when(!skill.enabled, |d| d.child(tag("desligada", false, cx)))
                            .when(skill.mode == SkillMode::Slash, |d| d.child(tag("só com /", false, cx)))
                            .child(hud(uses).flex_none().text_color(ink.faint))
                            .child(hud(from).truncate().text_color(ink.faint)),
                    ),
            )
            .child(
                // O clique na chave não abre a skill.
                div().flex_none().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(
                    Switch::new(SharedString::from(format!("on-{}", skill.name)))
                        .checked(skill.enabled)
                        .accessibility_label(format!("Ligar {}", skill.name))
                        .on_click(move |on, _, cx| {
                            let change = UpdateSkill {
                                name: toggle.clone(),
                                enabled: Some(*on),
                                ..Default::default()
                            };
                            tell(change, cx)
                        }),
                ),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.show(name.clone(), cx)))
    }
}

impl Render for Library {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(skills) = &self.skills else { return hud("Abrindo a biblioteca…").into_any_element() };
        if skills.is_empty() {
            return empty(
                "Nenhuma skill ainda",
                "Traga uma do GitHub, de uma pasta ou uma que as IAs deste computador já têm.",
                cx,
            )
            .size_full()
            .child(
                button("first-skill", "Adicionar a primeira", true, cx)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Goto::Add))),
            )
            .into_any_element();
        }
        let on = skills.iter().filter(|s| s.enabled).count();
        let filters = [(Filter::All, "Todas"), (Filter::On, "Ligadas"), (Filter::Off, "Desligadas")];
        let this = cx.entity();
        let filters = segmented("skill-filter", &filters, self.filter, cx, move |filter, _, cx| {
            this.update(cx, |this, cx| (this.filter = filter, cx.notify()).1);
        });
        let total = format!("{on} de {} ligadas", skills.len());
        let visible = self.visible(cx);
        let list = if visible.is_empty() {
            empty("Nada encontrado", "Troque a busca ou o filtro.", cx).size_full().into_any_element()
        } else {
            uniform_list(
                "skill-list",
                visible.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    let shown: Vec<SkillMeta> = {
                        let skills = this.skills.as_deref().unwrap_or_default();
                        visible[range].iter().filter_map(|&i| skills.get(i).cloned()).collect()
                    };
                    shown
                        .iter()
                        .map(|skill| {
                            this.check(&skill.name, cx);
                            this.row(skill, cx).into_any_element()
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .size_full()
            .into_any_element()
        };
        let side = match &self.open {
            Some((view, _)) => view.clone().into_any_element(),
            None => empty("Escolha uma skill", "Clique numa skill para ler o que ela ensina.", cx)
                .size_full()
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .mb_3()
                    .child(
                        div().w(px(240.)).child(
                            Input::new(&self.search).id("skill-search").prefix(icon(IconName::Search)),
                        ),
                    )
                    .child(filters)
                    .child(div().flex_1())
                    .child(hud(total).text_color(cx.ink().muted)),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .child(panel(cx).w(relative(0.46)).flex_none().h_full().child(list))
                    .child(div().flex_1().min_w_0().h_full().child(side)),
            )
            .into_any_element()
    }
}
