//! Onde rodam: este PC e as VPS em que um agent roda com o VeSTA fechado. Um lugar por vez.

mod connect;
mod detail;
mod install;
mod list;
mod runs;

use std::time::Duration;

use gpui_kit::*;
use vesta_contract::{
    Event,
    agents::{Agent, Agents},
    event::Domain,
    places::{HERE, PlaceView, Places},
};

use crate::{
    bridge::{ask, listen},
    kit::{heading, page},
    theme::ActiveInk,
};
use connect::{Connect, Joined};
use install::{Closed, Install};
use runs::Runs;

/// Uma execução que termina lá aparece sozinha com a tela aberta. O serviço decide quando ler uma VPS de novo.
const REREAD: Duration = Duration::from_secs(8);

/// O que está aberto no lugar da lista de agents.
enum Side {
    None,
    Connect(Entity<Connect>, #[allow(dead_code)] Subscription),
    Install(Entity<Install>, #[allow(dead_code)] Subscription),
}

pub struct PlacesScreen {
    places: Option<Vec<PlaceView>>,
    agents: Vec<Agent>,
    current: String,
    side: Side,
    runs: Option<Entity<Runs>>,
    /// Lendo o lugar de novo a pedido da pessoa.
    reading: bool,
    _tick: Task<()>,
}

impl PlacesScreen {
    pub fn new(cx: &mut Context<Self>) -> Self {
        listen(cx, |this: &mut Self, event, cx| match event {
            Event::Changed(Domain::Places) => this.load(cx),
            Event::Changed(Domain::Agents) => this.load_agents(cx),
            _ => {}
        });
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REREAD).await;
                if this.update(cx, |this, cx| this.load(cx)).is_err() {
                    break;
                }
            }
        });
        let this = Self {
            places: None,
            agents: Vec::new(),
            current: HERE.into(),
            side: Side::None,
            runs: None,
            reading: false,
            _tick: tick,
        };
        this.load(cx);
        this.load_agents(cx);
        this
    }

    fn load(&self, cx: &mut Context<Self>) {
        ask(Places, cx, |this, places, cx| {
            if !places.iter().any(|p| p.id == this.current) {
                this.pick(HERE.into(), cx);
            }
            this.places = Some(places);
            cx.notify();
        });
    }

    fn load_agents(&self, cx: &mut Context<Self>) {
        ask(Agents, cx, |this, agents, cx| {
            this.agents = agents;
            cx.notify();
        });
    }

    fn pick(&mut self, id: String, cx: &mut Context<Self>) {
        (self.current, self.side, self.runs) = (id, Side::None, None);
        cx.notify();
    }

    fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| Connect::new(window, cx));
        let watch = cx.subscribe(&form, |this, _, Joined(place), cx| match place {
            Some(place) => this.pick(place.clone(), cx),
            None => this.close_side(cx),
        });
        self.side = Side::Connect(form, watch);
        cx.notify();
    }

    fn install(&mut self, place: &PlaceView, cx: &mut Context<Self>) {
        let there = |a: &&Agent| !place.agents.iter().any(|p| p.agent.as_ref() == Some(&a.id));
        let agents = self.agents.iter().filter(there).cloned().collect();
        let form = cx.new(|_| Install::new(place.clone(), agents));
        let watch = cx.subscribe(&form, |this, _, _: &Closed, cx| this.close_side(cx));
        self.side = Side::Install(form, watch);
        cx.notify();
    }

    fn close_side(&mut self, cx: &mut Context<Self>) {
        self.side = Side::None;
        self.load(cx);
        cx.notify();
    }

    fn toggle_runs(&mut self, agent: &str, cx: &mut Context<Self>) {
        let open = self.runs.take().filter(|r| r.read(cx).agent() == agent);
        if open.is_none() {
            let (agent, place) = (agent.to_owned(), self.current.clone());
            self.runs = Some(cx.new(|cx| Runs::new(agent, place, cx)));
        }
        cx.notify();
    }
}

impl Render for PlacesScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = "Trabalham sem você.";
        let text = "Um agent instalado num lugar roda pelo agendador de lá, com o VeSTA fechado.";
        let top = heading(9, "Onde rodam", title, text, cx);
        let Some(places) = &self.places else {
            let wait = div().text_color(cx.ink().muted).child("Lendo os lugares…");
            return page("places", div().child(top).child(wait));
        };
        let main = match &self.side {
            Side::Connect(form, _) => form.clone().into_any_element(),
            Side::Install(form, _) => form.clone().into_any_element(),
            Side::None => match places.iter().find(|p| p.id == self.current) {
                Some(place) => self.place(place, cx).into_any_element(),
                None => div().into_any_element(),
            },
        };
        let body = div()
            .flex()
            .items_start()
            .gap_5()
            .child(self.list(places, cx))
            .child(div().flex_1().min_w_0().child(main));
        page("places", div().child(top).child(body))
    }
}
