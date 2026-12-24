//! A agenda da consolidação.

use anyhow::{Result, bail};
use chrono::{Datelike, Days, Local, NaiveTime, TimeZone};
use vesta_contract::memory::{Schedule, ScheduleKind};

fn time_of(schedule: &Schedule) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(&schedule.time, "%H:%M").ok()
}

pub fn normalize(mut schedule: Schedule) -> Result<Schedule> {
    if time_of(&schedule).is_none() {
        schedule.time = "08:30".into();
    }
    if ![1, 2, 3, 4, 6, 8, 12].contains(&schedule.hours) {
        schedule.hours = 4;
    }
    schedule.days.retain(|d| *d <= 6);
    schedule.days.sort_unstable();
    schedule.days.dedup();
    if schedule.kind == ScheduleKind::Weekly && schedule.days.is_empty() {
        bail!("Escolha ao menos um dia da semana");
    }
    Ok(schedule)
}

/// A próxima vez depois de `from`, no horário local; `None` quando só roda a pedido.
pub fn next_run(schedule: &Schedule, from: i64) -> Option<i64> {
    match schedule.kind {
        ScheduleKind::Manual => return None,
        ScheduleKind::Interval => return Some(from + i64::from(schedule.hours) * 3_600_000),
        _ => {}
    }
    let time = time_of(schedule)?;
    let today = Local.timestamp_millis_opt(from).single()?.date_naive();
    (0..9).filter_map(|n| today.checked_add_days(Days::new(n))).find_map(|date| {
        let day = date.weekday().num_days_from_sunday() as u8;
        let wanted = match schedule.kind {
            ScheduleKind::Daily => true,
            ScheduleKind::Weekdays => (1..=5).contains(&day),
            _ => schedule.days.contains(&day),
        };
        // Uma hora que o horário de verão pulou fica para o dia seguinte.
        let at = Local.from_local_datetime(&date.and_time(time)).earliest()?.timestamp_millis();
        (wanted && at > from).then_some(at)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Timelike;

    #[test]
    fn schedules_fire_strictly_after_now_and_weekly_needs_a_day() {
        let monday = Local.with_ymd_and_hms(2026, 11, 23, 10, 0, 0).unwrap().timestamp_millis();
        let at = |ms: i64| {
            let t = Local.timestamp_millis_opt(ms).unwrap();
            (t.day(), t.hour())
        };
        let daily = Schedule::default();
        assert_eq!(next_run(&daily, monday).map(at), Some((24, 3)));
        let sunday = Schedule { kind: ScheduleKind::Weekly, days: vec![0], ..Schedule::default() };
        assert_eq!(next_run(&sunday, monday).map(at), Some((29, 3)));
        let every = Schedule { kind: ScheduleKind::Interval, hours: 6, ..Schedule::default() };
        assert_eq!(next_run(&every, monday), Some(monday + 6 * 3_600_000));
        assert_eq!(next_run(&Schedule { kind: ScheduleKind::Manual, ..daily }, monday), None);
        assert!(normalize(Schedule { kind: ScheduleKind::Weekly, ..Schedule::default() }).is_err());
    }
}
