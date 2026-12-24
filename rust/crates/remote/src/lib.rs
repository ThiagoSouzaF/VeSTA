//! O controle remoto pelo celular. Desligado por padrão; desligado, não há porta, tarefa nem relógio.
//!
//! Fala com o app do celular (`mobile/`) o mesmo protocolo HTTP e WebSocket do VeSTA anterior, e tudo o que ele
//! mostra ou faz passa pelo hub.

mod allow;
mod approvals;
mod assets;
mod calls;
mod clients;
mod config;
mod feed;
mod gate;
mod http;
mod limiter;
mod net;
mod quests;
mod refusal;
mod server;
mod service;
mod shared;
mod tailscale;
#[cfg(test)]
mod tests;
mod tokens;
mod usage;
mod view;
mod ws;

use std::path::PathBuf;

use anyhow::Result;
use vesta_hub::Hub;
use vesta_store::Store;

pub(crate) use crate::shared::Core;
pub use server::Timings;
pub use tailscale::{Cli, Fake};

/// O que os testes trocam: os prazos e o Tailscale.
#[derive(Clone, Default)]
pub struct Options {
    pub tailscale: Cli,
    pub times: Timings,
}

/// `web`: a pasta com o app do celular já compilado (o `dist-mobile`).
pub fn mount(hub: &Hub, store: &Store, web: PathBuf) -> Result<()> {
    mount_with(hub, store, web, Options::default())
}

pub fn mount_with(hub: &Hub, store: &Store, web: PathBuf, options: Options) -> Result<()> {
    service::mount(hub, store, web, options)
}
