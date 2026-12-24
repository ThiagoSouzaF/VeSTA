//! Escolher quais agents passam a rodar num lugar.

use std::collections::BTreeSet;

use gpui_kit::{assets::IconName, prelude::FluentBuilder, *};
use vesta_contract::{
    agents::{Agent, describe_schedule},
    places::{InstallAgents, PlaceView},
};

use crate::{
    bridge::{notify, request},
    format::plural,
    kit::{button, button_off, empty, hud, icon, pressable, section, warning},
    theme::ActiveInk,
};

pub struct Closed;
impl EventEmitter<Closed> for Install {}

pub struct Install {
    place: PlaceView,
    agents: Vec<Agent>,
    chosen: BTreeSet<String>,
    busy: bool,
    /// Por que cada um não foi.
    failures: Vec<String>,
}

impl Install {
    pub fn new(place: PlaceView, agents: Vec<Agent>) -> Self {
        Self { place, agents, chosen: BTreeSet::new(), busy: false, failures: Vec::new() }
    }

    fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.chosen.remove(id) {
            self.chosen.insert(id.into());
        }
        cx.notify();
    }

    fn install(&mut self, cx: &mut Context<Self>) {
        (self.busy, self.failures) = (true, Vec::new());
        cx.notify();
        let agents = self.chosen.iter().cloned().collect();
        let done = request(InstallAgents { place: self.place.id.clone(), agents }, cx);
        cx.spawn(async move |this, cx| {
            let done = done.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match done {
                    Ok(replies) => this.installed(replies, cx),
                    Err(error) => this.failures = vec![error.to_string()],
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn installed(&mut self, replies: Vec<(String, Option<String>)>, cx: &mut Context<Self>) {
        let name = |id: &str| self.agents.iter().find(|a| a.id == id).map_or("Agent", |a| &a.name).to_owned();
        let failures: Vec<_> =
            replies.iter().filter_map(|(id, why)| Some(format!("{}: {}", name(id), why.as_ref()?))).collect();
        let done = replies.len() - failures.len();
        if done > 0 {
            notify(
                format!("{} em {}", plural(done, "agent instalado", "agents instalados"), self.place.name),
                cx,
            );
        }
        if failures.is_empty() {
            return cx.emit(Closed);
        }
        self.agents.retain(|a| !replies.iter().any(|(id, why)| *id == a.id && why.is_none()));
        self.chosen.retain(|id| self.agents.iter().any(|a| a.id == *id));
        self.failures = failures;
    }

    fn row(&self, agent: &Agent, cx: &Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let ai = self.place.ais.iter().find(|ai| ai.provider == agent.provider);
        let ready = ai.is_some_and(|ai| ai.installed);
        let on = self.chosen.contains(&agent.id);
        let id = agent.id.clone();
        let detail = if ready {
            describe_schedule(&agent.schedule)
        } else {
            let note = ai.map(|ai| ai.note.as_str()).filter(|note| !note.is_empty());
            format!(
                "{} não roda aqui: {}",
                agent.provider.name(),
                note.unwrap_or("não está instalada neste lugar")
            )
        };
        let mark = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(18.))
            .border_1()
            .border_color(ink.line)
            .when(on, |d| d.bg(ink.ink).text_color(ink.paper).child(icon(IconName::Check).size(px(12.))));
        pressable(SharedString::from(format!("choose-{id}")), agent.name.clone())
            .flex()
            .items_center()
            .gap_3()
            .p_3()
            .bg(ink.panel)
            .border_1()
            .border_color(if on { ink.ink } else { ink.border })
            .when(!ready, |d| d.opacity(0.55))
            .child(mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div().font_weight(FontWeight::MEDIUM).text_color(ink.ink).child(agent.name.clone()),
                    )
                    .child(div().text_sm().text_color(ink.muted).child(detail)),
            )
            .child(hud(agent.provider.name()).text_color(ink.muted))
            .when(ready, |d| d.on_click(cx.listener(move |this, _, _, cx| this.toggle(&id, cx))))
    }
}

impl Render for Install {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let back = button("close-install", "Cancelar", false, cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed)));
        let label = plural(self.chosen.len(), "agent", "agents");
        let go = match (self.busy, self.chosen.is_empty()) {
            (true, _) => button_off("Instalando…", cx).into_any_element(),
            (false, true) => button_off("Instalar", cx).into_any_element(),
            (false, false) => button("install", format!("Instalar {label}"), true, cx)
                .on_click(cx.listener(|this, _, _, cx| this.install(cx)))
                .into_any_element(),
        };
        let none = "Crie um agent na tela Agents, ou todos já estão neste lugar.";
        let title = format!("Instalar em {}", self.place.name);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(section(&title, cx))
            .children(self.failures.iter().map(|why| warning(why.clone(), cx)))
            .when(self.agents.is_empty(), |d| d.child(empty("Nenhum agent para instalar", none, cx)))
            .children(self.agents.iter().map(|agent| self.row(agent, cx)))
            .child(div().flex().gap_2().child(go).child(back))
    }
}
