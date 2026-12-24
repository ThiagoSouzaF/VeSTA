//! A mesa de trabalho: projetos, preferências e uso.

mod projects;
mod settings;
mod usage;

use anyhow::Result;
use vesta_hub::Hub;
use vesta_store::Store;

pub fn mount(hub: &Hub, store: &Store) -> Result<()> {
    projects::mount(hub, store);
    settings::mount(hub, store);
    usage::mount(hub, store)
}
