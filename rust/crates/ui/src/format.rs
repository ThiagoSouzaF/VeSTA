//! Datas e números como a pessoa lê.

use chrono::{Datelike, Local, TimeZone};
use vesta_contract::now;

const MONTHS: [&str; 12] =
    ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"];

/// Hoje mostra a hora; o resto, o dia.
pub fn when(ms: i64) -> String {
    let (Some(at), Some(today)) =
        (Local.timestamp_millis_opt(ms).single(), Local.timestamp_millis_opt(now()).single())
    else {
        return String::new();
    };
    if at.date_naive() == today.date_naive() {
        return at.format("%H:%M").to_string();
    }
    let day = format!("{} de {}", at.day(), MONTHS[at.month0() as usize]);
    if at.year() == today.year() { day } else { format!("{day}. de {}", at.year()) }
}

/// Um horário com o dia: "24 de dez às 03:00".
pub fn moment(ms: i64) -> String {
    let Some(at) = Local.timestamp_millis_opt(ms).single() else { return String::new() };
    format!("{} de {} às {}", at.day(), MONTHS[at.month0() as usize], at.format("%H:%M"))
}

/// 1234 → "1,2 mil".
pub fn count(n: u64) -> String {
    let short = |v: f64, unit: &str| format!("{v:.1} {unit}").replace('.', ",").replace(",0 ", " ");
    match n {
        0..1_000 => n.to_string(),
        1_000..999_950 => short(n as f64 / 1e3, "mil"),
        _ => short(n as f64 / 1e6, "mi"),
    }
}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// 1536 → "1,5 KB".
pub fn size(bytes: u64) -> String {
    let short = |v: f64, unit: &str| format!("{v:.1} {unit}").replace('.', ",").replace(",0 ", " ");
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => short(bytes as f64 / 1024., "KB"),
        1_048_576..1_073_741_824 => short(bytes as f64 / 1_048_576., "MB"),
        _ => short(bytes as f64 / 1_073_741_824., "GB"),
    }
}

/// Quanto falta para um horário: "2 h 10 min".
pub fn until(ms: i64) -> String {
    let minutes = ((ms - now()) / 60_000).max(0);
    match (minutes / 1440, minutes / 60 % 24, minutes % 60) {
        (0, 0, m) => format!("{m} min"),
        (0, h, m) => format!("{h} h {m} min"),
        (d, h, _) => format!("{} {h} h", plural(d as usize, "dia", "dias")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_like_portuguese() {
        assert_eq!(
            ["12", "1,2 mil", "3 mil", "2,5 mi"],
            [12, 1_234, 3_000, 2_500_000].map(count).each_ref().map(|s| s.as_str())
        );
        assert_eq!(count(999_999), "1 mi");
    }
}
