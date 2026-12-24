//! O resumo de uso que a tela "Uso" do celular lê: hoje e os últimos 7 dias de cada IA.

use std::collections::BTreeMap;

use chrono::{Days, NaiveDate};
use serde_json::{Value, json};
use vesta_contract::{
    ai::Provider,
    usage::{DayTotals, Usage},
};

#[derive(Default)]
struct Totals {
    today: DayTotals,
    week: DayTotals,
}

fn add(into: &mut DayTotals, day: &DayTotals) {
    into.tokens.add(&day.tokens);
    into.turns += day.turns;
}

pub fn summary(usage: &Usage, today: NaiveDate) -> Value {
    let mut by: BTreeMap<Provider, Totals> = BTreeMap::new();
    for back in 0..7 {
        let Some(date) = today.checked_sub_days(Days::new(back)) else { break };
        for (provider, day) in usage.daily.get(&date.format("%Y-%m-%d").to_string()).into_iter().flatten() {
            let totals = by.entry(*provider).or_default();
            add(&mut totals.week, day);
            if back == 0 {
                add(&mut totals.today, day);
            }
        }
    }
    for provider in usage.rate_limit.keys() {
        by.entry(*provider).or_default();
    }
    let by: serde_json::Map<String, Value> = by
        .into_iter()
        .map(|(provider, t)| {
            let cost = t.week.tokens.cost_usd > 0.0;
            (provider.id().into(), json!({ "today": t.today, "week": t.week, "hasCost": cost }))
        })
        .collect();
    json!({ "rateLimit": usage.rate_limit, "byProvider": by })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_week_is_the_last_seven_calendar_days() {
        let mut usage = Usage::default();
        for (date, turns) in [("2026-03-10", 1), ("2026-03-04", 2), ("2026-03-03", 4)] {
            let day = DayTotals { turns, ..Default::default() };
            usage.daily.entry(date.into()).or_default().insert(Provider::Claude, day);
        }
        let out = summary(&usage, NaiveDate::from_ymd_opt(2026, 3, 10).unwrap());
        assert_eq!(out["byProvider"]["claude"]["today"]["turns"], 1);
        assert_eq!(out["byProvider"]["claude"]["week"]["turns"], 3);
        assert_eq!(out["byProvider"]["claude"]["hasCost"], false);
    }
}
