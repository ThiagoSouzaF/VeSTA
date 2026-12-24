//! Quando um agent roda: o próximo horário, o texto da agenda e a nova tentativa depois de um problema.

use chrono::{DateTime, Datelike, Days, Local, NaiveTime, TimeZone};

use super::{Agent, RunStatus, Schedule, ScheduleKind, Trigger, Verdict};

const HOUR: i64 = 3_600_000;
/// Uma execução com problema é tentada de novo 1 h depois, e outra vez 4 h depois.
const RETRY_DELAYS: [i64; 2] = [HOUR, 4 * HOUR];
const DAY_NAMES: [&str; 7] = ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"];

pub(super) fn local(ms: i64) -> DateTime<Local> {
    Local.timestamp_millis_opt(ms).earliest().unwrap_or_default()
}

pub(super) fn time_of(text: &str) -> Option<NaiveTime> {
    let (h, m) = text.split_once(':')?;
    let two = |s: &str| s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit());
    if !two(h) || !two(m) {
        return None;
    }
    NaiveTime::from_hms_opt(h.parse().ok()?, m.parse().ok()?, 0)
}

/// O próximo horário estritamente depois de `from` (hora local); `None` quando só roda a pedido.
pub fn next_run(schedule: &Schedule, from: i64) -> Option<i64> {
    let day_fits = |day: u8| match schedule.kind {
        ScheduleKind::Daily => true,
        ScheduleKind::Weekdays => (1..=5).contains(&day),
        _ => schedule.days.contains(&day),
    };
    match schedule.kind {
        ScheduleKind::Manual => None,
        ScheduleKind::Interval => Some(from + i64::from(schedule.hours.max(1)) * HOUR),
        _ => {
            let time = time_of(&schedule.time).unwrap_or(NaiveTime::from_hms_opt(8, 30, 0)?);
            let today = local(from).date_naive();
            (0..8).filter_map(|n| today.checked_add_days(Days::new(n))).find_map(|date| {
                if !day_fits(date.weekday().num_days_from_sunday() as u8) {
                    return None;
                }
                let naive = date.and_time(time);
                // Numa virada de horário de verão a hora pode não existir: vale a seguinte.
                let at = Local.from_local_datetime(&naive).earliest().or_else(|| {
                    Local.from_local_datetime(&(naive + chrono::Duration::hours(1))).earliest()
                })?;
                Some(at.timestamp_millis()).filter(|at| *at > from)
            })
        }
    }
}

/// Como a agenda aparece na tela.
pub fn describe_schedule(s: &Schedule) -> String {
    let at = format!(" às {}", s.time);
    match s.kind {
        ScheduleKind::Manual => "Só quando você pedir".into(),
        ScheduleKind::Interval if s.hours == 1 => "A cada hora".into(),
        ScheduleKind::Interval => format!("A cada {} horas", s.hours),
        ScheduleKind::Daily => format!("Todo dia{at}"),
        ScheduleKind::Weekdays => format!("Dias úteis{at}"),
        ScheduleKind::Weekly if s.days.len() == 7 => format!("Todo dia{at}"),
        ScheduleKind::Weekly => {
            let names: Vec<&str> =
                s.days.iter().filter_map(|d| DAY_NAMES.get(usize::from(*d)).copied()).collect();
            let list = match names.split_last() {
                Some((last, rest)) if !rest.is_empty() => format!("{} e {last}", rest.join(", ")),
                _ => names.concat(),
            };
            let mut chars = list.chars();
            let first = chars.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
            format!("{first}{}{at}", chars.as_str())
        }
    }
}

impl Agent {
    /// Nunca para quem só roda a pedido, espera a pessoa ou roda em outro lugar, nem depois de a pessoa parar ou de um
    /// começo que não aconteceu.
    fn next_retry(&self) -> Option<i64> {
        if !self.enabled || self.schedule.kind == ScheduleKind::Manual || self.installed_somewhere() {
            return None;
        }
        let last = self.runs.first()?;
        if last.status != RunStatus::Error || last.verdict == Some(Verdict::NeedsYou) || last.stopped {
            return None;
        }
        last.chat_id.as_ref()?;
        let tried = self.runs.iter().take_while(|r| r.trigger == Trigger::Retry).count();
        Some(last.ended_at? + RETRY_DELAYS.get(tried)?)
    }

    /// Marca a próxima vez: o horário da agenda ou a nova tentativa, o que vier antes.
    pub fn reschedule(&mut self, now: i64) {
        let at = self.enabled.then(|| next_run(&self.schedule, now)).flatten();
        self.retry_at = self.next_retry();
        self.next_run_at = [at, self.retry_at].into_iter().flatten().min();
    }

    /// Quando o relógio do app precisa olhar este agent.
    pub fn wake_at(&self) -> Option<i64> {
        let waits = self.enabled && !self.is_running() && !self.installed_somewhere();
        self.next_run_at.filter(|_| waits)
    }
}
