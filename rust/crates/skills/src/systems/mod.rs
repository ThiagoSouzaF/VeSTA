//! Skill Systems: skills que só fazem sentido juntas, guardadas fora da biblioteca.

mod chat;
mod detect;
pub mod engine;
pub mod judge;
pub mod library;
pub mod runtime;
mod sources;

use std::sync::Arc;

use vesta_contract::systems::*;

use crate::{Ctx, on, on_async};

pub fn serve(ctx: &Arc<Ctx>) {
    on(ctx, |c, _: Systems| Ok(c.systems.list()));
    on(ctx, |c, _: FoundSystems| Ok(engine::found(c)));
    on_async(ctx, engine::scan);
    on(ctx, |c, r| engine::install(c, r));
    on(ctx, |c, r| engine::update(c, r));
    on(ctx, |c, r| engine::read(c, r));
    on(ctx, |c, r| engine::delete(c, r));
    on_async(ctx, chat::use_system);
    on(ctx, |c, ChatSystemOf { chat }| chat::current(c, &chat));
    on_async(ctx, chat::context);
    on(ctx, |c, r| chat::spent(c, r));
}
