//! As IAs: onde cada CLI está, como é aberta e o que ela diz enquanto responde.

mod command;
mod connections;
mod driver;
mod hints;
mod limits;
mod locate;
mod mcp;
mod merge;
mod parser;
mod prompt;
mod session;
mod terminal;

pub use connections::{connections, mount};
pub use hints::memory_hint;
pub use prompt::Prompt;
pub use session::*;
pub use terminal::terminal;
