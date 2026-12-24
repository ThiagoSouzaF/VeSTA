//! Limite de tentativas por chave (endereço ou aparelho): tentativas demais na janela bloqueiam por um tempo.

use std::{collections::HashMap, sync::Mutex};

const MAX_ENTRIES: usize = 2000;

#[derive(Default)]
struct Entry {
    hits: Vec<i64>,
    blocked_until: i64,
}

pub struct Limiter {
    max: usize,
    window_ms: i64,
    block_ms: i64,
    entries: Mutex<HashMap<String, Entry>>,
}

impl Limiter {
    pub fn new(max: usize, window_ms: i64, block_ms: i64) -> Self {
        Self { max, window_ms, block_ms, entries: Mutex::default() }
    }

    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<String, Entry>> {
        self.entries.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// `Err` com quantos segundos esperar.
    pub fn check(&self, key: &str, now: i64) -> Result<(), i64> {
        match self.entries().get(key) {
            Some(e) if e.blocked_until > now => Err((e.blocked_until - now + 999) / 1000),
            _ => Ok(()),
        }
    }

    pub fn hit(&self, key: &str, now: i64) {
        let mut entries = self.entries();
        if entries.len() >= MAX_ENTRIES {
            entries.retain(|_, e| e.blocked_until > now || e.hits.iter().any(|t| now - t < self.window_ms));
            // Numa enxurrada de endereços diferentes a memória continua limitada.
            while entries.len() >= MAX_ENTRIES {
                let Some(any) = entries.keys().next().cloned() else { break };
                entries.remove(&any);
            }
        }
        let entry = entries.entry(key.into()).or_default();
        entry.hits.retain(|t| now - t < self.window_ms);
        entry.hits.push(now);
        if entry.hits.len() >= self.max {
            entry.blocked_until = now + self.block_ms;
            entry.hits.clear();
        }
    }

    pub fn reset(&self, key: &str) {
        self.entries().remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn too_many_attempts_block_for_a_while() {
        let limiter = Limiter::new(3, 1000, 5000);
        for now in [0, 1] {
            limiter.hit("a", now);
        }
        assert!(limiter.check("a", 2).is_ok());
        limiter.hit("a", 2);
        assert_eq!(limiter.check("a", 3), Err(5));
        assert!(limiter.check("b", 3).is_ok());
        assert!(limiter.check("a", 5002).is_ok());
        for now in [6000, 8000, 10_000] {
            limiter.hit("a", now);
        }
        assert!(limiter.check("a", 10_001).is_ok(), "fora da janela não conta");
    }
}
