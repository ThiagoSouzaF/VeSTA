//! Conectar uma VPS: os passos aparecem antes, com o comando de cada um, e depois com o resultado.

use gpui_kit::{
    component::input::{Input, InputEvent, InputState},
    *,
};
use vesta_contract::places::{ConnectPlace, Step, StepStatus, connect_plan};

use crate::{
    bridge::request,
    kit::{button, button_off, field, panel, section, tag, warning},
    theme::{ActiveInk, MONO},
};

/// O lugar conectado; `None` se a pessoa desistiu.
pub struct Joined(pub Option<String>);
impl EventEmitter<Joined> for Connect {}

pub struct Connect {
    name: Entity<InputState>,
    host: Entity<InputState>,
    port: Entity<InputState>,
    busy: bool,
    steps: Vec<Step>,
    error: Option<String>,
    _watch: [Subscription; 2],
}

impl Connect {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut input = |hint: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let (name, host, port) = (input("minha-vps"), input("usuario@servidor"), input("22"));
        // Os passos mostram o endereço enquanto ele é escrito.
        let watch = [&host, &port].map(|input| {
            cx.subscribe(input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    (this.steps, this.error) = (Vec::new(), None);
                    cx.notify();
                }
            })
        });
        Self { name, host, port, busy: false, steps: Vec::new(), error: None, _watch: watch }
    }

    fn port(&self, cx: &App) -> u16 {
        self.port.read(cx).value().trim().parse().unwrap_or(22)
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        (self.busy, self.steps, self.error) = (true, Vec::new(), None);
        cx.notify();
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let place = ConnectPlace { name: text(&self.name), host: text(&self.host), port: self.port(cx) };
        let done = request(place, cx);
        cx.spawn(async move |this, cx| {
            let done = done.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match done {
                    Ok(done) => {
                        this.steps = done.steps;
                        if done.place.is_some() {
                            cx.emit(Joined(done.place));
                        }
                    }
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn step(&self, i: usize, label: &str, command: &str, cx: &App) -> Div {
        let ink = cx.ink();
        let done = self.steps.get(i);
        let mark = match done.map(|s| s.status) {
            None => tag(format!("{}", i + 1), false, cx),
            Some(StepStatus::Ok) => tag("ok", false, cx),
            Some(StepStatus::Warn) => tag("atenção", true, cx),
            Some(StepStatus::Error) => tag("falhou", true, cx),
        };
        let detail = done.map(|s| s.detail.clone()).filter(|d| !d.is_empty());
        div()
            .flex()
            .items_start()
            .gap_3()
            .p_3()
            .border_b_1()
            .border_color(ink.border)
            .child(div().w(px(64.)).flex_none().flex().child(mark))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_color(ink.ink).child(label.to_owned()))
                    .child(div().font_family(MONO).text_sm().text_color(ink.muted).child(command.to_owned()))
                    .children(detail.map(|d| div().w_full().text_sm().child(d))),
            )
    }
}

impl Render for Connect {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let host = self.host.read(cx).value().to_string();
        let plan = connect_plan(&host, self.port(cx));
        let rows: Vec<_> = if self.steps.is_empty() {
            plan.iter().enumerate().map(|(i, (label, command))| self.step(i, label, command, cx)).collect()
        } else {
            self.steps.iter().enumerate().map(|(i, s)| self.step(i, &s.label, &s.command, cx)).collect()
        };
        let go = match (self.busy, host.trim().is_empty()) {
            (true, _) => button_off("Conectando…", cx).into_any_element(),
            (false, true) => button_off("Conectar", cx).into_any_element(),
            (false, false) => button("connect", "Conectar", true, cx)
                .on_click(cx.listener(|this, _, _, cx| this.connect(cx)))
                .into_any_element(),
        };
        let back = button("close-connect", "Cancelar", false, cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Joined(None))));
        let text = "O VeSTA usa o ssh do Windows com a sua chave, a mesma do terminal. Nenhuma senha é pedida nem guardada.";
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(section("Conectar uma VPS", cx))
            .child(div().w_full().text_color(cx.ink().muted).child(text))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(field("Endereço", Input::new(&self.host).id("place-host"), cx).flex_1())
                    .child(field("Porta", Input::new(&self.port).id("place-port"), cx).w(px(90.)))
                    .child(field("Nome", Input::new(&self.name).id("place-name"), cx).w(px(200.))),
            )
            .children(self.error.clone().map(|error| warning(error, cx)))
            .child(panel(cx).children(rows))
            .child(div().flex().gap_2().child(go).child(back))
    }
}
