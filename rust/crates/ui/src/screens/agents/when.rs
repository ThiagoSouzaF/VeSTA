//! Quando o agent roda, com a frase que diz a próxima vez enquanto a pessoa escolhe.

use gpui_kit::{component::input::Input, prelude::FluentBuilder, *};
use vesta_contract::agents::{ScheduleKind, describe_schedule, next_run};

use super::{
    fields::{chip, hint},
    form::{AgentForm, timed},
    words,
};
use crate::kit::{field, picker, section};

const KINDS: [(ScheduleKind, &str); 5] = [
    (ScheduleKind::Manual, "Quando eu pedir"),
    (ScheduleKind::Daily, "Todo dia"),
    (ScheduleKind::Weekdays, "Dias úteis"),
    (ScheduleKind::Weekly, "Dias da semana"),
    (ScheduleKind::Interval, "A cada tantas horas"),
];
const HOURS: [u32; 7] = [1, 2, 3, 4, 6, 8, 12];
/// Segunda primeiro; 0 é domingo.
const WEEK: [(u8, &str); 7] =
    [(1, "Seg"), (2, "Ter"), (3, "Qua"), (4, "Qui"), (5, "Sex"), (6, "Sáb"), (0, "Dom")];
impl AgentForm {
    pub(super) fn when(&self, cx: &Context<Self>) -> Div {
        let current = &self.input.schedule;
        let kind = current.kind;
        let this = cx.entity();
        let kinds = KINDS.iter().map(|&(k, name)| (k, name.into())).collect();
        let kinds = picker("agent-schedule", kinds, &kind, cx, move |kind, _, cx| {
            this.update(cx, |this, cx| {
                this.change(cx, |f| {
                    f.input.schedule.kind = kind;
                    // "Dias da semana" precisa começar com algum dia marcado.
                    if f.input.schedule.days.is_empty() {
                        f.input.schedule.days = vec![1];
                    }
                })
            });
        });
        let this = cx.entity();
        let hours = HOURS.iter().map(|&h| (h, format!("A cada {h} h").into())).collect();
        let hours = picker("agent-hours", hours, &current.hours, cx, move |hours, _, cx| {
            this.update(cx, |this, cx| this.change(cx, |f| f.input.schedule.hours = hours));
        });
        let days = WEEK.iter().map(|&(day, name)| {
            let on = current.days.contains(&day);
            chip(("agent-day", day as usize), name, on, cx).on_click(cx.listener(move |this, _, _, cx| {
                this.change(cx, |f| {
                    let days = &mut f.input.schedule.days;
                    if on {
                        days.retain(|d| *d != day);
                    } else {
                        days.push(day);
                        days.sort_unstable();
                    }
                })
            }))
        });
        let now = vesta_contract::now();
        let mut preview = describe_schedule(current);
        if let Some(next) = next_run(current, now) {
            preview = format!("{preview} · próxima: {}", words::when(next, now));
        }
        if kind == ScheduleKind::Weekly && current.days.is_empty() {
            preview = "Escolha ao menos um dia.".into();
        }
        let catch_up = self.option(
            "agent-catch-up",
            "Recuperar horário perdido",
            "Se o VeSTA estava fechado na hora, roda uma vez ao abrir.",
            self.input.catch_up,
            |input, on| input.catch_up = on,
            cx,
        );
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section("Quando", cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap_3()
                    .child(field("Agenda", kinds, cx))
                    .when(kind == ScheduleKind::Interval, |d| d.child(field("Intervalo", hours, cx)))
                    .when(timed(kind), |d| {
                        let time = div().w(px(90.)).child(Input::new(&self.time).id("agent-time"));
                        d.child(field("Hora", time, cx))
                    }),
            )
            .when(kind == ScheduleKind::Weekly, |d| {
                d.child(div().flex().flex_wrap().gap_1().children(days.collect::<Vec<_>>()))
            })
            .child(hint(preview, cx))
            .when(kind != ScheduleKind::Manual, |d| d.child(catch_up))
    }
}
