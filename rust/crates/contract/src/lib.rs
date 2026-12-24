//! O contrato do VeSTA: os tipos, os pedidos e os eventos que as partes trocam pelo hub.
//!
//! É o único crate que as telas e os serviços conhecem uns dos outros. Uma tela nunca importa um serviço, e um
//! serviço nunca importa outro: quem precisa de algo faz um [`Request`]; quem mudou algo publica um [`Event`].

pub mod agents;
pub mod ai;
pub mod attachments;
pub mod backup;
pub mod chat;
pub mod event;
pub mod files;
pub mod memory;
pub mod places;
pub mod project;
pub mod quests;
pub mod redact;
pub mod refine;
pub mod remote;
pub mod settings;
pub mod skills;
pub mod systems;
pub mod teams;
pub mod tools;
pub mod updates;
pub mod usage;
pub mod voice;

pub use event::Event;

/// Um pedido atendido por exatamente um serviço.
pub trait Request: Send + 'static {
    type Reply: Send + 'static;
}

/// Liga um pedido à sua resposta: `request!(StopChat => ());`
#[macro_export]
macro_rules! request {
    ($($name:ty => $reply:ty;)+) => {
        $(impl $crate::Request for $name { type Reply = $reply; })+
    };
}

/// Campos que esta versão não conhece. Voltam para o disco como vieram, para nada se perder na importação.
pub type Extra = serde_json::Map<String, serde_json::Value>;

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Agora, em milissegundos desde 1970 (o formato que o VeSTA sempre gravou).
pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
