//! Quando um trabalho automático roda (consolidação da memória, refino). Quem usa diz como gravar.

use gpui_kit::{
    TestSupportExt,
    component::input::{Input, InputEvent, InputState},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::memory::{Schedule, ScheduleKind};

use crate::{
    bridge::notify,
    kit::{field, panel, picker, section},
    paint,
    theme::ActiveInk,
};

const KINDS: [(ScheduleKind, &str); 5] = [
    (ScheduleKind::Manual, "Só quando eu mandar"),
    (ScheduleKind::Interval, "De tempos em tempos"),
    (ScheduleKind::Daily, "Todo dia"),
    (ScheduleKind::Weekdays, "Dias úteis"),
    (ScheduleKind::Weekly, "Dias da semana"),
];
const HOURS: [u32; 7] = [1, 2, 3, 4, 6, 8, 12];
/// Segunda primeiro; 0 é domingo.
const WEEK: [(u8, &str); 7] =
    [(1, "Seg"), (2, "Ter"), (3, "Qua"), (4, "Qui"), (5, "Sex"), (6, "Sáb"), (0, "Dom")];

fn valid_time(text: &str) -> bool {
    let Some((h, m)) = text.split_once(':') else { return false };
    let under = |part: &str, limit: u32| part.parse::<u32>().is_ok_and(|n| n < limit);
    m.len() == 2 && under(h, 24) && under(m, 60)
}

/// Como gravar a agenda que a pessoa mudou.
pub type Save = fn(Schedule, &mut App);

pub struct Scheduler {
    save: Save,
    schedule: Schedule,
    time: Entity<InputState>,
    /// O campo é reescrito no próximo desenho, onde há janela.
    stale: bool,
    _watch: Subscription,
}

impl Scheduler {
    pub fn new(save: Save, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let time = cx.new(|cx| InputState::new(window, cx).placeholder("03:00"));
        let watch = cx.subscribe(&time, |this: &mut Self, time, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                return;
            }
            let text = time.read(cx).value().trim().to_owned();
            if text == this.schedule.time {
                return;
            }
            if !valid_time(&text) {
                return notify("Escreva a hora assim: 03:00.", cx);
            }
            (this.save)(Schedule { time: text, ..this.schedule.clone() }, cx);
        });
        Self { save, schedule: Schedule::default(), time, stale: true, _watch: watch }
    }

    pub fn show(&mut self, schedule: Schedule, cx: &mut Context<Self>) {
        self.stale |= schedule.time != self.schedule.time;
        self.schedule = schedule;
        cx.notify();
    }

    fn days(&self, cx: &App) -> Div {
        let ink = cx.ink();
        let save = self.save;
        let days = WEEK.iter().map(|&(day, name)| {
            let on = self.schedule.days.contains(&day);
            let schedule = self.schedule.clone();
            div()
                .id(("weekday", day as usize))
                .role(Role::CheckBox)
                .aria_label(name)
                .test_support()
                .relative()
                .px_2()
                .py_1()
                .cursor_pointer()
                .border_1()
                .border_color(ink.line)
                .text_color(if on { ink.paper } else { ink.muted })
                .when(on, |d| d.child(paint::cut(ink.ink, None)))
                .child(div().relative().child(name))
                .on_click(move |_, _, cx| {
                    let mut schedule = schedule.clone();
                    if on {
                        schedule.days.retain(|d| *d != day);
                    } else {
                        schedule.days.push(day);
                    }
                    save(schedule, cx);
                })
        });
        div().flex().flex_wrap().gap_1().children(days.collect::<Vec<_>>())
    }
}

impl Render for Scheduler {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.stale) {
            let time = self.schedule.time.clone();
            self.time.update(cx, |input, cx| input.set_value(time, window, cx));
        }
        let ink = cx.ink();
        let schedule = self.schedule.clone();
        let kind = schedule.kind;
        let save = self.save;
        let base = schedule.clone();
        let kinds = KINDS.iter().map(|&(k, name)| (k, name.into())).collect();
        let kinds = picker("schedule-kind", kinds, &kind, cx, move |kind, _, cx| {
            let mut next = Schedule { kind, ..base.clone() };
            // "Dias da semana" precisa começar com algum dia marcado.
            if next.days.is_empty() {
                next.days = vec![1];
            }
            save(next, cx);
        });
        let base = schedule.clone();
        let hours = HOURS.iter().map(|&h| (h, format!("A cada {h} h").into())).collect();
        let hours = picker("schedule-hours", hours, &schedule.hours, cx, move |hours, _, cx| {
            save(Schedule { hours, ..base.clone() }, cx);
        });
        let timed = matches!(kind, ScheduleKind::Daily | ScheduleKind::Weekdays | ScheduleKind::Weekly);
        panel(cx)
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .child(section("Quando", cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap_4()
                    .child(field("Agenda", kinds, cx))
                    .when(kind == ScheduleKind::Interval, |d| d.child(field("Intervalo", hours, cx)))
                    .when(timed, |d| {
                        let time =
                            div().w(px(90.)).child(Input::new(&self.time).id("schedule-time").h(px(30.)));
                        d.child(field("Hora", time, cx))
                    }),
            )
            .when(kind == ScheduleKind::Weekly, |d| d.child(self.days(cx)))
            .when(kind != ScheduleKind::Manual, |d| {
                d.child(
                    div()
                        .text_sm()
                        .text_color(ink.muted)
                        .child("Só roda com o VeSTA aberto. Um horário perdido roda ao abrir."),
                )
            })
    }
}
