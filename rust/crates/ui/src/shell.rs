//! A casca: barra de título, trilho e a tela aberta. Só uma tela existe por vez; sair dela libera o que ela carregou.

use std::{collections::HashSet, time::Duration};

use gpui_kit::{
    TestSupportExt,
    assets::IconName,
    component::{ActiveTheme, TitleBar, tooltip::Tooltip},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    Event,
    chat::{Running, TurnStatus},
    event::Domain,
    refine::Target,
    settings::{GetSettings, Settings},
};

use crate::{
    approval::Approvals,
    bridge::{self, ask, listen, notice},
    kit::{hud, icon, icon_button},
    nav::{self, Route},
    paint,
    rain::Rain,
    screens, theme,
    theme::ActiveInk,
    zoom,
};

const NOTICE_TIME: Duration = Duration::from_secs(6);

gpui_kit::actions!(vesta, [NewChat, Back, Forward]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-n", NewChat, None),
        KeyBinding::new("alt-left", Back, None),
        KeyBinding::new("alt-right", Forward, None),
    ]);
    // No app, e não num elemento: valem mesmo sem nada em foco.
    cx.on_action(|_: &NewChat, cx| nav::go(Route::Chat { chat: None, project: None }, cx));
    cx.on_action(|_: &Back, cx| nav::back(cx));
    cx.on_action(|_: &Forward, cx| nav::forward(cx));
}

pub struct Shell {
    screen: AnyView,
    rain: Entity<Rain>,
    approvals: Entity<Approvals>,
    running: HashSet<String>,
    /// A Vesta aparece no trilho.
    mascot: bool,
    /// O último turno falhou: a Vesta mostra até algo novo acontecer.
    failed: bool,
    notice_timer: Option<Task<()>>,
    _watch: [Subscription; 2],
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let nav = nav::shared(cx);
        let screen = screens::open(nav.read(cx).here().clone(), window, cx);
        let watch = [
            cx.observe_in(&nav, window, |this, nav, window, cx| {
                this.screen = screens::open(nav.read(cx).here().clone(), window, cx);
                cx.notify();
            }),
            cx.observe(&notice(cx), |this, _, cx| this.hide_notice_later(cx)),
        ];
        ask(Running, cx, |this, running, cx| {
            this.running = running.into_iter().collect();
            cx.notify();
        });
        listen(cx, Self::on_event);
        Self::load_settings(cx);
        // Para uma segunda abertura do app trazer esta janela, é preciso ter a janela em mãos.
        let mut events = bridge::events(cx);
        cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.recv().await {
                if matches!(event, Event::Called)
                    && this.update_in(cx, |_, window, _| window.activate_window()).is_err()
                {
                    break;
                }
            }
        })
        .detach();
        crate::update::check_at_start(window, cx);
        let approvals = cx.new(Approvals::new);
        let rain = cx.new(|cx| Rain::new(window, cx));
        Self {
            screen,
            rain,
            approvals,
            running: HashSet::new(),
            mascot: true,
            failed: false,
            notice_timer: None,
            _watch: watch,
        }
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::TurnStarted { chat } => {
                self.running.insert(chat);
                self.failed = false;
            }
            Event::TurnEnded { chat, status } => {
                self.running.remove(&chat);
                self.failed = status == TurnStatus::Error;
            }
            Event::Changed(Domain::Settings) => return Self::load_settings(cx),
            _ => return,
        }
        cx.notify();
    }

    fn load_settings(cx: &mut Context<Self>) {
        ask(GetSettings, cx, |this, settings: Settings, cx| {
            this.mascot = settings.mascot;
            theme::apply(&settings, cx);
            zoom::apply(&settings, cx);
            this.rain.update(cx, |rain, cx| rain.turn(settings.rains(), cx));
            cx.notify();
        });
    }

    fn hide_notice_later(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if notice(cx).read(cx).0.is_none() {
            return;
        }
        self.notice_timer = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(NOTICE_TIME).await;
            cx.update(|cx| notice(cx).update(cx, |notice, cx| (notice.0 = None, cx.notify()).0));
        }));
    }

    fn title_bar(&self, cx: &App) -> impl IntoElement {
        let ink = cx.ink();
        TitleBar::new()
            .bg(ink.bg)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(img("mascot/mark-128.webp").size(px(18.)))
                    .child(div().font_weight(FontWeight::BOLD).text_color(ink.ink).child("VeSTA")),
            )
            .child(hud("// Mantenha a chama acesa").text_color(ink.faint))
    }

    fn rail(&self, cx: &App) -> impl IntoElement {
        let ink = cx.ink();
        let here = nav::shared(cx).read(cx).here().clone();
        let in_chat = matches!(here, Route::Chat { .. });
        let new_chat = Route::Chat { chat: None, project: None };
        let state = match (self.running.is_empty(), self.failed) {
            (false, _) => "working",
            (true, true) => "error",
            (true, false) => "idle",
        };
        div()
            .flex()
            .flex_col()
            .items_center()
            .flex_none()
            .w(px(60.))
            .py_3()
            .gap_1()
            .bg(ink.panel)
            .border_r_1()
            .border_color(ink.border)
            .children(self.mascot.then(|| {
                div().size(px(40.)).mb_2().p(px(2.)).bg(ink.paper).border_1().border_color(ink.ink).child(
                    img(SharedString::from(format!("mascot/state-{state}.webp")))
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
            }))
            .child(rail_item(IconName::LayoutGrid, "Início", here == Route::Home, 0, Route::Home, cx))
            .child(rail_item(IconName::MessageSquare, "Conversas", in_chat, 0, new_chat, cx))
            .child(rail_item(
                IconName::Activity,
                "Atividade",
                here == Route::Activity,
                self.running.len(),
                Route::Activity,
                cx,
            ))
            .child(rail_item(
                IconName::Swords,
                "Quests",
                matches!(here, Route::Quests(_)),
                0,
                Route::Quests(None),
                cx,
            ))
            .child(rail_item(
                IconName::Bot,
                "Agents",
                matches!(here, Route::Agents | Route::Refine(Target::Agent { .. })),
                0,
                Route::Agents,
                cx,
            ))
            .child(rail_item(
                IconName::Network,
                "Equipes",
                matches!(here, Route::Teams(_)),
                0,
                Route::Teams(None),
                cx,
            ))
            .child(rail_item(IconName::Server, "Onde rodam", here == Route::Places, 0, Route::Places, cx))
            .child(div().w(px(24.)).h(px(1.)).my_2().bg(ink.border))
            .child(rail_item(IconName::Brain, "Memória", here == Route::Memory, 0, Route::Memory, cx))
            .child(rail_item(
                IconName::BookOpen,
                "Skills",
                matches!(here, Route::Skills | Route::RefineAuto | Route::Refine(Target::Skill { .. })),
                0,
                Route::Skills,
                cx,
            ))
            .child(div().w(px(24.)).h(px(1.)).my_2().bg(ink.border))
            .child(rail_item(IconName::ChartColumn, "Uso", here == Route::Usage, 0, Route::Usage, cx))
            .child(rail_item(
                IconName::Layers,
                "Conexões",
                here == Route::Connections,
                0,
                Route::Connections,
                cx,
            ))
            .child(div().flex_1())
            .child(rail_item(
                IconName::Settings,
                "Preferências",
                here == Route::Settings,
                0,
                Route::Settings,
                cx,
            ))
    }

    fn steps(&self, cx: &App) -> impl IntoElement {
        let nav = nav::shared(cx);
        let nav = nav.read(cx);
        let (back, forward) = (nav.can_back(), nav.can_forward());
        div()
            .absolute()
            .top_2()
            .right_3()
            .flex()
            .child(
                icon_button("back", IconName::ArrowLeft, "Voltar", cx)
                    .when(!back, |d| d.opacity(0.3))
                    .on_click(|_, _, cx| nav::back(cx)),
            )
            .child(
                icon_button("forward", IconName::ArrowRight, "Avançar", cx)
                    .when(!forward, |d| d.opacity(0.3))
                    .on_click(|_, _, cx| nav::forward(cx)),
            )
    }
}

fn rail_item(
    name: IconName,
    label: &'static str,
    active: bool,
    count: usize,
    to: Route,
    cx: &App,
) -> impl IntoElement {
    let ink = cx.ink();
    div()
        .id(label)
        .role(Role::Button)
        .aria_label(label)
        .test_support()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .size(px(40.))
        .cursor_pointer()
        .text_color(if active { ink.paper } else { ink.muted })
        .when(active, |d| d.child(paint::cut(ink.ink, None)))
        .when(!active, |d| d.hover(|s| s.bg(ink.hover).text_color(ink.ink)))
        .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
        .child(icon(name).size(px(18.)))
        .when(count > 0, |d| {
            d.child(
                div()
                    .absolute()
                    .top(px(-2.))
                    .right(px(-2.))
                    .px_1()
                    .bg(ink.ink)
                    .border_1()
                    .border_color(ink.paper)
                    .text_color(ink.paper)
                    .child(hud(count.to_string()).font_weight(FontWeight::BOLD)),
            )
        })
        .on_click(move |_, _, cx| nav::go(to.clone(), cx))
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let message = notice(cx).read(cx).0.clone();
        let full = StyleRefinement::default().size_full();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(ink.bg)
            .text_color(ink.text)
            .font_family(theme::BODY)
            .relative()
            .child(self.title_bar(cx))
            .child(
                div().flex().flex_1().min_h_0().child(self.rail(cx)).child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(paint::screentone(cx.theme().is_dark()))
                        .child(div().absolute().inset_0().child(self.rain.clone()))
                        // Guardada pronta: a chuva se mexe sem redesenhar a tela inteira.
                        .child(div().relative().size_full().child(self.screen.clone().cached(full)))
                        .child(self.steps(cx))
                        .children(message.map(|text| {
                            div().absolute().bottom_4().right_4().max_w(px(440.)).child(
                                div()
                                    .id("notice")
                                    .cursor_pointer()
                                    .child(crate::kit::warning(text, cx))
                                    .on_click(|_, _, cx| {
                                        bridge::notice(cx).update(cx, |n, cx| (n.0 = None, cx.notify()).0)
                                    }),
                            )
                        })),
                ),
            )
            .child(self.approvals.clone())
    }
}
