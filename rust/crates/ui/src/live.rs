//! Os eventos que mudam uma resposta aos poucos, aplicados do mesmo jeito em toda tela que a mostra.

use vesta_contract::{
    Event,
    chat::{Activity, Message},
};

/// O chat e a mensagem que o evento muda, se ele for um pedaço de resposta.
pub fn target(event: &Event) -> Option<(&str, &str)> {
    match event {
        Event::Text { chat, message, .. }
        | Event::Activity { chat, message, .. }
        | Event::Subagent { chat, message, .. } => Some((chat, message)),
        _ => None,
    }
}

pub fn apply(message: &mut Message, event: Event) {
    match event {
        Event::Text { text, .. } => message.text += &text,
        Event::Activity { activity, .. } => {
            put(&mut message.activities, activity, |a: &Activity, b| a.id.is_some() && a.id == b.id)
        }
        Event::Subagent { subagent, .. } => {
            put(&mut message.subagents, subagent, |a, b| a.tool_use_id == b.tool_use_id)
        }
        _ => {}
    }
}

fn put<T>(list: &mut Vec<T>, item: T, same: impl Fn(&T, &T) -> bool) {
    match list.iter_mut().find(|old| same(old, &item)) {
        Some(old) => *old = item,
        None => list.push(item),
    }
}
