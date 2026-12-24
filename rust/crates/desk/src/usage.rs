//! Quanto cada IA gastou por dia e quanto falta das janelas do plano.

use std::sync::{Arc, Mutex};

use anyhow::Result;
use vesta_contract::{
    Event,
    ai::Provider,
    event::Domain,
    now,
    usage::{GetUsage, RecordCost, RecordRateLimit, Usage},
};
use vesta_hub::Hub;
use vesta_store::Store;

const KEY: &str = "usage";
const VERSION: u32 = 2;
/// Dias guardados.
const KEEP: usize = 120;

pub fn mount(hub: &Hub, store: &Store) -> Result<()> {
    let mut saved: Usage = store.record(KEY)?.unwrap_or_default();
    upgrade(&mut saved);
    let book = Arc::new(Book { hub: hub.clone(), store: store.clone(), usage: Mutex::new(saved) });

    let b = book.clone();
    hub.serve(move |_: GetUsage| {
        let book = b.clone();
        async move { book.change(|_| false) }
    });
    let b = book.clone();
    hub.serve(move |cost: RecordCost| {
        let book = b.clone();
        async move { book.change(|usage| add_cost(usage, cost)).map(drop) }
    });
    hub.serve(move |limit: RecordRateLimit| {
        let book = book.clone();
        async move { book.change(|usage| set_limit(usage, limit)).map(drop) }
    });
    Ok(())
}

struct Book {
    hub: Hub,
    store: Store,
    usage: Mutex<Usage>,
}

impl Book {
    /// Aplica a mudança e grava só se ela disser que mudou algo.
    fn change(&self, change: impl FnOnce(&mut Usage) -> bool) -> Result<Usage> {
        let mut usage = self.usage.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if change(&mut usage) {
            self.store.save_record(KEY, &*usage)?;
            self.hub.emit(Event::Changed(Domain::Usage));
        }
        Ok(usage.clone())
    }
}

fn add_cost(usage: &mut Usage, cost: RecordCost) -> bool {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let day = usage.daily.entry(today).or_default().entry(cost.provider).or_default();
    day.tokens.add(&cost.tokens);
    day.turns += u32::from(cost.turn);
    while usage.daily.len() > KEEP {
        usage.daily.pop_first();
    }
    true
}

fn set_limit(usage: &mut Usage, limit: RecordRateLimit) -> bool {
    if limit.windows.is_empty() && !limit.replace {
        return false;
    }
    let current = usage.rate_limit.entry(limit.provider).or_default();
    if limit.replace {
        current.windows.clear();
    }
    for window in limit.windows {
        match current.windows.iter_mut().find(|w| w.id == window.id) {
            Some(old) => *old = window,
            None => current.windows.push(window),
        }
    }
    current.updated_at = Some(now());
    current.plan_type = limit.plan_type.or(current.plan_type.take());
    true
}

/// Até a versão 1, Codex e Drael contavam o cache dentro da entrada e o VeSTA o somava de novo.
fn upgrade(usage: &mut Usage) {
    if usage.v >= VERSION {
        return;
    }
    for day in usage.daily.values_mut() {
        for provider in [Provider::Codex, Provider::Drael] {
            if let Some(totals) = day.get_mut(&provider) {
                let tokens = &mut totals.tokens;
                tokens.input_tokens = tokens.input_tokens.saturating_sub(tokens.cache_tokens);
            }
        }
    }
    usage.v = VERSION;
}
