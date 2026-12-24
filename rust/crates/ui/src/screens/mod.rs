mod activity;
mod agents;
mod chat;
mod connections;
mod home;
mod memory;
mod places;
mod quests;
mod refine;
mod settings;
mod skills;
mod teams;
mod usage;

use gpui_kit::*;

use crate::nav::Route;

pub fn bind_keys(cx: &mut App) {
    chat::bind_keys(cx);
}

pub fn open(route: Route, window: &mut Window, cx: &mut App) -> AnyView {
    match route {
        Route::Home => cx.new(|cx| home::Home::new(window, cx)).into(),
        Route::Chat { chat, project } => cx.new(|cx| chat::ChatScreen::new(chat, project, window, cx)).into(),
        Route::Agents => cx.new(agents::AgentsScreen::new).into(),
        Route::Activity => cx.new(activity::ActivityScreen::new).into(),
        Route::Quests(id) => quests::open(id, window, cx),
        Route::Teams(id) => teams::open(id, window, cx),
        Route::Places => cx.new(places::PlacesScreen::new).into(),
        Route::Memory => cx.new(|cx| memory::MemoryScreen::new(window, cx)).into(),
        Route::Skills => cx.new(|cx| skills::SkillsScreen::new(window, cx)).into(),
        Route::Refine(target) => cx.new(|cx| refine::RefineScreen::new(target, window, cx)).into(),
        Route::RefineAuto => cx.new(|cx| refine::RefineAutoScreen::new(window, cx)).into(),
        Route::Usage => cx.new(usage::UsageScreen::new).into(),
        Route::Connections => cx.new(connections::ConnectionsScreen::new).into(),
        Route::Settings => cx.new(|cx| settings::SettingsScreen::new(window, cx)).into(),
    }
}
