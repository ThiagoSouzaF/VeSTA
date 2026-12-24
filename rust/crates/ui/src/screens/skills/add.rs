//! Trazer skills: de uma pasta, de um link do GitHub ou das IAs deste computador.

use std::collections::HashSet;

use gpui_kit::{
    component::input::{Input, InputEvent, InputState},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    Event,
    ai::{Connection, Connections, Provider},
    event::Domain,
    skills::{NativeSkill, NativeSkills, Scan, ScanInput, ScanSkills},
};

use super::Goto;
use crate::{
    bridge::{ask, listen, notify, request},
    kit::{button, button_off, hud, panel, segmented},
    theme::ActiveInk,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Origin {
    Disk,
    Github,
    Ais,
}

/// Quem adapta, quando a pessoa pede isso.
#[derive(Default)]
pub struct Adapter {
    pub provider: Provider,
    pub model: String,
    pub keep_language: bool,
}

pub struct AddView {
    from: Origin,
    url: Entity<InputState>,
    pub search: Entity<InputState>,
    /// Lendo uma origem ou criando os rascunhos.
    pub busy: bool,
    /// O que foi lido; a tela passa a ser a escolha das skills.
    pub scan: Option<Scan>,
    pub picked: HashSet<usize>,
    pub native: Option<Vec<NativeSkill>>,
    pub connections: Vec<Connection>,
    pub adapter: Adapter,
    _watch: [Subscription; 2],
}

impl EventEmitter<Goto> for AddView {}

impl AddView {
    pub fn new(url: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let link = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://github.com/dono/repositorio")
                .default_value(url.clone().unwrap_or_default())
        });
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Buscar nas IAs"));
        let watch = [
            cx.subscribe(&link, |this: &mut Self, _, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } => this.read_link(cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        listen(cx, |this: &mut Self, event, cx| {
            // O que acabou de entrar passa a aparecer como "já no VeSTA".
            if matches!(event, Event::Changed(Domain::Skills)) && this.native.is_some() {
                this.load_native(cx);
            }
        });
        let from = if url.is_some() { Origin::Github } else { Origin::Disk };
        let mut this = Self {
            from,
            url: link,
            search,
            busy: false,
            scan: None,
            picked: HashSet::new(),
            native: None,
            connections: Vec::new(),
            adapter: Adapter::default(),
            _watch: watch,
        };
        ask(Connections::default(), cx, |this: &mut Self, connections, cx| {
            if let Some(first) = connections.iter().find(|c| c.exe.is_some()) {
                this.adapter.provider = first.provider;
            }
            this.connections = connections;
            cx.notify();
        });
        if url.is_some() {
            this.read_link(cx);
        }
        this
    }

    fn load_native(&mut self, cx: &mut Context<Self>) {
        ask(NativeSkills, cx, |this: &mut Self, native, cx| {
            this.native = Some(native);
            cx.notify();
        });
    }

    fn set_from(&mut self, from: Origin, cx: &mut Context<Self>) {
        self.from = from;
        if from == Origin::Ais && self.native.is_none() {
            self.load_native(cx);
        }
        cx.notify();
    }

    pub fn read(&mut self, input: ScanInput, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let reply = request(ScanSkills(input), cx);
        cx.spawn(async move |this, cx| {
            let reply = reply.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match reply {
                    Ok(scan) => this.found(scan),
                    Err(error) => notify(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// O que já está no VeSTA começa desmarcado: trazer de novo troca a versão atual.
    fn found(&mut self, scan: Scan) {
        let new: HashSet<usize> = scan.candidates.iter().filter(|c| !c.exists).map(|c| c.key).collect();
        self.picked = if new.is_empty() { scan.candidates.iter().map(|c| c.key).collect() } else { new };
        self.scan = Some(scan);
    }

    fn read_link(&mut self, cx: &mut Context<Self>) {
        let url = self.url.read(cx).value().trim().to_owned();
        if !url.is_empty() {
            self.read(ScanInput::Github(url), cx);
        }
    }

    fn choose(&mut self, folder: bool, cx: &mut Context<Self>) {
        let options =
            PathPromptOptions { files: !folder, directories: folder, multiple: false, prompt: None };
        let paths = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let _ = this.update(cx, |this, cx| {
                if let Some(path) = paths.first() {
                    this.read(ScanInput::Path(path.to_string_lossy().into_owned()), cx);
                }
            });
        })
        .detach();
    }

    fn disk(&self, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        panel(cx)
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink.ink)
                    .child("De uma pasta deste computador"),
            )
            .child(div().text_color(ink.muted).child(
                "Escolha a pasta da skill (a que tem o SKILL.md), uma pasta com várias, ou um arquivo .md.",
            ))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button("choose-folder", "Escolher pasta", true, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.choose(true, cx))),
                    )
                    .child(
                        button("choose-file", "Escolher arquivo", false, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.choose(false, cx))),
                    ),
            )
    }

    fn github(&self, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let go = if self.busy || self.url.read(cx).value().trim().is_empty() {
            button_off("Ler", cx).into_any_element()
        } else {
            button("read-link", "Ler", true, cx)
                .on_click(cx.listener(|this, _, _, cx| this.read_link(cx)))
                .into_any_element()
        };
        panel(cx)
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().font_weight(FontWeight::BOLD).text_color(ink.ink).child("De um link do GitHub"))
            .child(div().text_color(ink.muted).child(
                "Uma skill ou um repositório inteiro. Nada é instalado antes de você revisar e salvar.",
            ))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.url).id("skill-link")))
                    .child(go),
            )
    }
}

impl Render for AddView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.scan.is_some() {
            return self.pick(cx).into_any_element();
        }
        let sources =
            [(Origin::Disk, "Pasta ou arquivo"), (Origin::Github, "GitHub"), (Origin::Ais, "Das minhas IAs")];
        let this = cx.entity();
        let sources = segmented("add-from", &sources, self.from, cx, move |from, _, cx| {
            this.update(cx, |this, cx| this.set_from(from, cx));
        });
        let body = match self.from {
            Origin::Disk => self.disk(cx).into_any_element(),
            Origin::Github => self.github(cx).into_any_element(),
            Origin::Ais => self.native_list(cx).into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(sources)
                    .when(self.busy, |d| d.child(hud("Lendo…").text_color(cx.ink().muted))),
            )
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }
}
