//! As quests: a lista (onde também se cria uma) e o detalhe de cada uma. A rota escolhe qual das duas existe.

mod bits;
mod detail;
mod list;
mod new;
mod order;
mod planning;
mod step_form;
mod steps;

use gpui_kit::*;

pub fn open(id: Option<String>, window: &mut Window, cx: &mut App) -> AnyView {
    match id {
        Some(id) => cx.new(|cx| detail::Detail::new(id, window, cx)).into(),
        None => cx.new(list::QuestList::new).into(),
    }
}
