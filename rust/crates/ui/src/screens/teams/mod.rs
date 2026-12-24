//! As equipes: a lista (com o que espera a pessoa) e a equipe aberta, com a mesa, o quadro e as conversas.

mod asks;
mod board;
mod form;
mod form_limits;
mod head;
mod list;
mod log;
mod member_form;
mod stage;
mod stage_card;
mod talk;
mod talk_thread;
mod view;
mod wires;
mod words;

use gpui_kit::*;

pub fn open(id: Option<String>, window: &mut Window, cx: &mut App) -> AnyView {
    match id {
        Some(id) => cx.new(|cx| view::TeamView::new(id, window, cx)).into(),
        None => cx.new(list::TeamList::new).into(),
    }
}
