//! Sistemas: skills que só funcionam juntas. Os que o VeSTA guarda, os achados nas IAs e como instalar.

use gpui_kit::{
    component::input::{Input, InputEvent, InputState},
    *,
};
use vesta_contract::{
    Event,
    event::Domain,
    systems::{FoundSystem, FoundSystems, ScanSystem, SystemInput, SystemMeta, SystemPreview, Systems},
};

use super::{Goto, preview::Preview};
use crate::{
    bridge::{ask, listen, notify, request},
    kit::{button, button_off, empty, hud, panel, section},
    theme::ActiveInk,
};

pub struct SystemsView {
    pub systems: Option<Vec<SystemMeta>>,
    found: Option<Vec<FoundSystem>>,
    url: Entity<InputState>,
    reading: bool,
    pub preview: Option<Preview>,
    /// O sistema com a lista de skills aberta.
    pub open: Option<String>,
    _watch: Subscription,
}

impl EventEmitter<Goto> for SystemsView {}

impl SystemsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let url = cx.new(|cx| InputState::new(window, cx).placeholder("Link do GitHub de um sistema"));
        let watch =
            cx.subscribe_in(&url, window, |this: &mut Self, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.read_link(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            });
        listen(cx, |this: &mut Self, event, cx| {
            if matches!(event, Event::Changed(Domain::Systems)) {
                this.load(cx);
            }
        });
        let mut this = Self {
            systems: None,
            found: None,
            url,
            reading: false,
            preview: None,
            open: None,
            _watch: watch,
        };
        this.load(cx);
        ask(FoundSystems, cx, |this: &mut Self, found, cx| {
            this.found = Some(found);
            cx.notify();
        });
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        ask(Systems, cx, |this: &mut Self, systems, cx| {
            this.systems = Some(systems);
            cx.notify();
        });
    }

    /// Lê uma origem e mostra o que ela traz antes de instalar.
    pub fn read(&mut self, input: SystemInput, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading {
            return;
        }
        self.reading = true;
        cx.notify();
        let reply = request(ScanSystem(input), cx);
        cx.spawn_in(window, async move |this, cx| {
            let reply = reply.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.reading = false;
                match reply {
                    Ok(preview) => this.show(preview, window, cx),
                    Err(error) => notify(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show(&mut self, preview: SystemPreview, window: &mut Window, cx: &mut Context<Self>) {
        self.preview = Some(Preview::new(preview, window, cx));
    }

    fn read_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.url.read(cx).value().trim().to_owned();
        if !url.is_empty() {
            self.read(SystemInput::Github(url), window, cx);
        }
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: false, directories: true, multiple: false, prompt: None };
        let paths = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(path) = paths.first() {
                    this.read(SystemInput::Folder(path.to_string_lossy().into_owned()), window, cx);
                }
            });
        })
        .detach();
    }

    fn import(&self, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let go = if self.reading || self.url.read(cx).value().trim().is_empty() {
            button_off(if self.reading { "Lendo…" } else { "Ler" }, cx).into_any_element()
        } else {
            button("read-system", "Ler", true, cx)
                .on_click(cx.listener(|this, _, window, cx| this.read_link(window, cx)))
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_color(ink.muted).child(
                "Um sistema é um conjunto de skills que só funciona junto. Ele só entra quando você o ativa num chat.",
            ))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.url).id("system-link")))
                    .child(go)
                    .child(
                        button("system-folder", "Escolher pasta", false, cx)
                            .on_click(cx.listener(|this, _, window, cx| this.choose_folder(window, cx))),
                    ),
            )
    }
}

impl Render for SystemsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(preview) = &self.preview {
            return self.preview_view(preview, cx).into_any_element();
        }
        let installed = match &self.systems {
            None => div().child(hud("Abrindo os sistemas…")),
            Some(list) if list.is_empty() => {
                empty("Nenhum sistema ainda", "Leia um link do GitHub ou traga um das suas IAs.", cx)
            }
            Some(list) => div()
                .flex()
                .flex_col()
                .gap_3()
                .children(list.iter().enumerate().map(|(i, s)| self.card(s, i, cx))),
        };
        let found = match &self.found {
            None => div().child(hud("Procurando nas suas IAs…")),
            Some(found) if found.is_empty() => {
                div().text_color(cx.ink().muted).child("Nenhum conjunto de skills nas suas IAs.")
            }
            Some(found) => {
                panel(cx).children(found.iter().enumerate().map(|(i, g)| self.found_row(g, i, cx)))
            }
        };
        div()
            .id("systems")
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.import(cx))
                    .child(section("No VeSTA", cx).mt_2())
                    .child(installed)
                    .child(section("Achados nas suas IAs", cx).mt_3())
                    .child(found),
            )
            .into_any_element()
    }
}
