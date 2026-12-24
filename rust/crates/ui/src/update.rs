//! Oferece uma versão nova. Nada é baixado sem a pessoa dizer sim.

use gpui_kit::*;
use vesta_contract::{
    chat::Running,
    settings::GetSettings,
    updates::{CheckUpdate, InstallUpdate, Release, UpdateCheck},
};

use crate::{
    bridge::{notify, request},
    kit::confirm,
};

/// A preferência que desliga a procura ao abrir.
pub const FLAG: &str = "autoUpdate";

/// Procura ao abrir, em silêncio se não houver nada novo.
pub fn check_at_start(window: &mut Window, cx: &mut App) {
    let settings = request(GetSettings, cx);
    window
        .spawn(cx, async move |cx| {
            let wanted = settings.await.is_ok_and(|s| s.extra.get(FLAG) != Some(&false.into()));
            if wanted {
                let _ = cx.update(|window, cx| check(true, window, cx));
            }
        })
        .detach();
}

pub fn check(quiet: bool, window: &mut Window, cx: &mut App) {
    let (found, running) = (request(CheckUpdate, cx), request(Running, cx));
    window
        .spawn(cx, async move |cx| {
            let found = found.await;
            let busy = running.await.is_ok_and(|chats| !chats.is_empty());
            let _ = cx.update(|window, cx| match found {
                Ok(UpdateCheck::Available(release)) => offer(release, busy, window, cx),
                _ if quiet => {}
                Ok(UpdateCheck::Current) => notify("Você já está na versão mais nova.", cx),
                Ok(UpdateCheck::Unavailable(why)) => notify(why, cx),
                Err(error) => notify(error.to_string(), cx),
            });
        })
        .detach();
}

fn offer(release: Release, busy: bool, window: &mut Window, cx: &mut App) {
    let busy = if busy { " Há respostas em andamento: elas serão interrompidas." } else { "" };
    let notes = if release.notes.is_empty() { String::new() } else { format!("\n\n{}", release.notes) };
    let detail =
        format!("O VeSTA fecha, instala e abre de novo. Suas conversas e memórias ficam.{busy}{notes}");
    let title = format!("VeSTA {} disponível", release.version);
    confirm(&title, &detail, "Atualizar agora", window, cx, move |cx| {
        notify("Baixando a atualização…", cx);
        let installing = request(InstallUpdate(release), cx);
        cx.spawn(async move |cx| {
            let result = installing.await;
            cx.update(|cx| match result {
                Ok(()) => cx.quit(),
                Err(error) => notify(format!("Não deu para atualizar: {error}"), cx),
            });
        })
        .detach();
    });
}
