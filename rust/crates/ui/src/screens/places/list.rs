//! Os lugares, e o que vale para todos eles.

use gpui_kit::{assets::IconName, component::switch::Switch, prelude::FluentBuilder, *};
use vesta_contract::{
    agents::RunStatus,
    places::{PlaceView, SetPlacesAuto, UpdateAllInstalls},
};

use super::PlacesScreen;
use crate::{
    bridge::{ask, notify, tell},
    format::plural,
    kit::{button, hud, icon, pressable, section, tag},
    theme::ActiveInk,
};

impl PlacesScreen {
    pub(super) fn list(&self, places: &[PlaceView], cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let auto = places.first().is_some_and(|p| p.auto);
        let stale: usize =
            places.iter().filter(|p| p.online).map(|p| p.agents.iter().filter(|a| a.outdated).count()).sum();
        let connect = button("connect-place", "Conectar uma VPS", false, cx)
            .on_click(cx.listener(|this, _, window, cx| this.connect(window, cx)));
        let update = button("update-all", format!("Atualizar todos ({stale})"), true, cx)
            .on_click(cx.listener(|_, _, _, cx| update_all(cx)));
        let explain = if auto {
            "O que mudar num agent vai para os lugares dele na próxima leitura."
        } else {
            "As mudanças esperam você atualizar em cada lugar."
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(250.))
            .gap_2()
            .child(section("Lugares", cx))
            .children(places.iter().map(|place| self.pick_row(place, cx)))
            .child(div().flex().child(connect))
            .child(
                div()
                    .mt_4()
                    .pt_4()
                    .border_t_1()
                    .border_color(ink.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_color(ink.ink)
                            .font_weight(FontWeight::MEDIUM)
                            .child("Levar mudanças sozinho"),
                    )
                    .child(
                        Switch::new("places-auto")
                            .checked(auto)
                            .on_click(|on, _, cx| tell(SetPlacesAuto(*on), cx)),
                    ),
            )
            .child(div().w_full().text_sm().text_color(ink.muted).child(explain))
            .when(stale > 0, |d| d.child(div().flex().child(update)))
    }

    fn pick_row(&self, place: &PlaceView, cx: &Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let active = place.id == self.current;
        let failed = place.agents.iter().filter(|a| failed(a)).count();
        let stale = place.agents.iter().filter(|a| a.outdated).count();
        let id = place.id.clone();
        let look = if place.target.is_some() { IconName::Globe } else { IconName::LayoutGrid };
        pressable(SharedString::from(format!("place-{id}")), place.name.clone())
            .p_3()
            .bg(ink.panel)
            .border_1()
            .border_color(if active { ink.ink } else { ink.border })
            .when(!active, |d| d.hover(|s| s.border_color(ink.line)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_color(ink.ink)
                    .child(icon(look))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::BOLD)
                            .child(place.name.clone()),
                    )
                    .child(hud(place.agents.len().to_string())),
            )
            .child(hud(&place.kind).text_color(ink.faint))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .when(!place.online, |d| d.child(tag("fora do ar", true, cx)))
                    .when(failed > 0, |d| d.child(tag(plural(failed, "falhou", "falharam"), true, cx)))
                    .when(place.runner_outdated, |d| d.child(tag("executor antigo", false, cx)))
                    .when(stale > 0, |d| {
                        d.child(tag(plural(stale, "desatualizado", "desatualizados"), false, cx))
                    }),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.pick(id.clone(), cx)))
    }
}

pub(super) fn failed(agent: &vesta_contract::places::PlaceAgentView) -> bool {
    agent.listed.last.as_ref().is_some_and(|l| l.status == RunStatus::Error)
}

fn update_all(cx: &mut Context<PlacesScreen>) {
    ask(UpdateAllInstalls(None), cx, |_, (done, failed), cx| {
        let mut text = plural(done, "atualizado", "atualizados");
        if failed > 0 {
            text += &format!(", {failed} não deu certo (veja o lugar)");
        }
        notify(text, cx);
    });
}
