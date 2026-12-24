//! A interface. Cada tela é dona do próprio estado e conversa com o resto só pelo hub.

mod activity;
mod approval;
mod assets;
mod attention;
mod bridge;
mod following;
mod format;
mod kit;
mod live;
mod native;
mod nav;
mod paint;
mod rain;
mod schedule;
mod screens;
mod shell;
mod theme;
mod update;
mod zoom;

use gpui_kit::{component::TitleBar, *};
use vesta_contract::settings::Settings;
use vesta_hub::Hub;

pub struct Options {
    pub hub: Hub,
    /// As preferências já lidas, para a primeira tela abrir com o tema certo.
    pub settings: Settings,
    /// O que avisar assim que a janela abrir.
    pub notice: Option<String>,
    /// Abre a janela fora da tela, para os testes não aparecerem na frente da pessoa.
    pub offscreen: bool,
}

/// Abre a janela e só volta quando o app fecha.
pub fn run(options: Options) {
    gpui_kit::application().with_assets(assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        assets::load_fonts(cx);
        theme::apply(&options.settings, cx);
        cx.set_reduce_motion(native::wants_less_motion());
        bridge::init(options.hub.clone(), cx);
        nav::init(cx);
        if let Some(text) = options.notice {
            bridge::notify(text, cx);
        }
        shell::bind_keys(cx);
        screens::bind_keys(cx);
        zoom::bind_keys(cx);
        zoom::apply(&options.settings, cx);

        let hub = options.hub.clone();
        let bounds = Bounds::centered(None, size(px(1240.), px(800.)), cx);
        let window = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(760.), px(520.))),
            focus: !options.offscreen,
            show: !options.offscreen,
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(window, cx, move |window, cx| {
            window.set_window_title("VeSTA");
            attention::watch(&hub, window, cx);
            if options.offscreen {
                native::show_far_away(window);
            }
            cx.new(|cx| shell::Shell::new(window, cx))
        })
        .detach_and_log_err(cx);
    });
}
