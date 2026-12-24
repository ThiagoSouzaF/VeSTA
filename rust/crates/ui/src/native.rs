//! O que só o Windows sabe fazer com a janela.

use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    Win32::{Foundation::HWND, UI::WindowsAndMessaging::*},
    core::BOOL,
};

fn handle(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
        _ => None,
    }
}

/// Pisca na barra de tarefas até a pessoa voltar para a janela.
pub fn flash(window: &Window) {
    if window.is_window_active() {
        return;
    }
    let Some(hwnd) = handle(window) else { return };
    let info = FLASHWINFO {
        cbSize: size_of::<FLASHWINFO>() as u32,
        hwnd,
        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        ..Default::default()
    };
    // SAFETY: `info` vive durante a chamada, e a janela é a deste app.
    let _ = unsafe { FlashWindowEx(&info) };
}

/// Mostra, sem ativar e longe de qualquer monitor, uma janela criada escondida. Pedir essa posição ao criar não
/// serve: o gpui a troca, calado, pelo centro do monitor principal.
pub fn show_far_away(window: &Window) {
    const AWAY: i32 = -20_000;
    let Some(hwnd) = handle(window) else { return };
    let quietly = SWP_NOACTIVATE | SWP_NOZORDER;
    // SAFETY: a janela é a deste app. Só aparece depois de já estar longe.
    unsafe {
        if SetWindowPos(hwnd, None, AWAY, AWAY, 0, 0, quietly | SWP_NOSIZE).is_ok() {
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, quietly | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
        }
    }
}

/// A opção "Efeitos de animação" do Windows, desligada.
pub fn wants_less_motion() -> bool {
    let mut animated = BOOL(1);
    let out = Some(std::ptr::from_mut(&mut animated).cast());
    // SAFETY: `out` aponta para um BOOL vivo, o que esta pergunta grava.
    let asked = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, out, Default::default()) };
    asked.is_ok() && !animated.as_bool()
}
