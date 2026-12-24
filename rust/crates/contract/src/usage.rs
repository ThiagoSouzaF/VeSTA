use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{ai::Provider, request};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Tokens {
    /// Entrada nova (sem o cache).
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_tokens: u64,
    pub cost_usd: f64,
}

impl Tokens {
    pub fn add(&mut self, other: &Tokens) {
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.cache_tokens += other.cache_tokens;
        self.cost_usd += other.cost_usd;
    }
    pub fn total(&self) -> u64 {
        self.input_tokens + self.output_tokens + self.cache_tokens
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DayTotals {
    #[serde(flatten)]
    pub tokens: Tokens,
    pub turns: u32,
}

/// Uma janela do plano (5 horas, semanal...).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Window {
    pub id: String,
    pub label: String,
    /// De 0 a 1.
    pub utilization: Option<f64>,
    pub resets_at: Option<i64>,
    pub duration_mins: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RateLimit {
    pub windows: Vec<Window>,
    pub updated_at: Option<i64>,
    pub plan_type: Option<String>,
}

/// Dia (`AAAA-MM-DD`) -> IA -> totais.
pub type Daily = BTreeMap<String, BTreeMap<Provider, DayTotals>>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Usage {
    pub v: u32,
    pub rate_limit: BTreeMap<Provider, RateLimit>,
    pub daily: Daily,
}

pub struct GetUsage;
/// Soma o que uma resposta gastou. `turn`: conta mais uma resposta no dia.
pub struct RecordCost {
    pub provider: Provider,
    pub tokens: Tokens,
    pub turn: bool,
}
pub struct RecordRateLimit {
    pub provider: Provider,
    pub windows: Vec<Window>,
    pub plan_type: Option<String>,
    /// Leitura completa: troca a lista em vez de atualizar as janelas recebidas.
    pub replace: bool,
}
/// Lê de novo as janelas do plano de quem responde a isso fora de um chat (o Codex).
pub struct RefreshLimits;

request! {
    RefreshLimits => ();
    GetUsage => Usage;
    RecordCost => ();
    RecordRateLimit => ();
}
