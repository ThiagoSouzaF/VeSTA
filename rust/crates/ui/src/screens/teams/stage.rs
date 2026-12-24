//! A mesa: um cartão por agent e o da pessoa, ligados pelos fios. Os cartões são arrastados com o mouse e o lugar é
//! gravado quando a pessoa solta.

use std::collections::BTreeMap;

use gpui_kit::{prelude::FluentBuilder, *};
use vesta_contract::teams::{HUMAN, Member, PlaceTeamCards, Point, Team};

use super::{stage_card, wires};
use crate::{
    bridge::tell,
    kit::{hud, panel},
    theme::ActiveInk,
};

pub const CARD_W: f32 = 184.;
pub const CARD_H: f32 = 84.;
/// Com menos que isto os cartões se sobrepõem; a mesa passa a rolar.
const MIN_HEIGHT: f32 = 460.;

/// A pessoa pediu para conversar com este membro (ou [`HUMAN`], para ver o que a espera).
pub struct TalkTo(pub String);
impl EventEmitter<TalkTo> for Stage {}

struct Drag {
    id: String,
    /// Onde o mouse começou e onde o centro do cartão estava.
    from: gpui_kit::Point<Pixels>,
    center: gpui_kit::Point<Pixels>,
    moved: bool,
}

#[derive(Default)]
pub struct Stage {
    team: Team,
    pub ahead: BTreeMap<String, u32>,
    /// Lugares escolhidos aqui e ainda não devolvidos pelo serviço.
    moved: BTreeMap<String, Point>,
    drag: Option<Drag>,
    /// O tamanho da mesa, conhecido depois do primeiro desenho.
    bounds: Bounds<Pixels>,
    /// Só os fios e cartões ligados a este ficam fortes.
    pub focus: Option<String>,
}

impl Stage {
    pub fn set_team(&mut self, team: Team, cx: &mut Context<Self>) {
        self.team = team;
        if self.drag.is_none() {
            self.moved.clear();
        }
        cx.notify();
    }

    pub fn set_ahead(&mut self, ahead: BTreeMap<String, u32>, cx: &mut Context<Self>) {
        self.ahead = ahead;
        cx.notify();
    }

    fn place(&self, id: &str) -> Point {
        if let Some(point) = self.moved.get(id) {
            return *point;
        }
        let member = |m: &Member| Point { x: m.x.unwrap_or(0.5), y: m.y.unwrap_or(0.5) };
        if id == HUMAN {
            // Sem lugar escolhido, a pessoa fica acima do líder.
            return self.team.you.unwrap_or_else(|| {
                let lead = self.team.lead().map(member).unwrap_or_default();
                Point { x: lead.x, y: (lead.y - 0.36).max(0.06) }
            });
        }
        self.team.member(id).map(member).unwrap_or_default()
    }

    /// O centro do cartão em pixels da mesa, sem deixar o cartão sair dela.
    pub fn center(&self, id: &str) -> gpui_kit::Point<Pixels> {
        let (w, h) = (f32::from(self.bounds.size.width), f32::from(self.bounds.size.height));
        let at = self.place(id);
        let inside =
            |v: f64, size: f32, card: f32| (v as f32 * size).min(size - card / 2. - 8.).max(card / 2. + 8.);
        point(px(inside(at.x, w, CARD_W)), px(inside(at.y, h, CARD_H)))
    }

    pub fn press(&mut self, id: String, at: gpui_kit::Point<Pixels>, cx: &mut Context<Self>) {
        let center = self.center(&id);
        self.drag = Some(Drag { id, from: at, center, moved: false });
        cx.notify();
    }

    fn drag_to(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let size = self.bounds.size;
        let Some(drag) = &mut self.drag else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            return self.release(cx);
        }
        let by = event.position - drag.from;
        drag.moved |= f32::from(by.x).abs() + f32::from(by.y).abs() > 4.;
        if drag.moved {
            let to = drag.center + by;
            let part =
                |v: Pixels, of: Pixels| f64::from(f32::from(v) / f32::from(of).max(1.)).clamp(0.05, 0.95);
            let point = Point { x: part(to.x, size.width), y: part(to.y, size.height) };
            self.moved.insert(drag.id.clone(), point);
            cx.notify();
        }
    }

    /// Soltar grava o lugar; um clique sem arrastar destaca as ligações do cartão.
    fn release(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else { return };
        if drag.moved {
            let positions = BTreeMap::from([(drag.id.clone(), self.place(&drag.id))]);
            tell(PlaceTeamCards { team: self.team.id.clone(), positions }, cx);
        } else {
            self.focus = (self.focus.as_ref() != Some(&drag.id)).then_some(drag.id);
        }
        cx.notify();
    }

    fn ids(&self) -> impl Iterator<Item = &str> {
        std::iter::once(HUMAN).chain(self.team.members.iter().map(|m| m.id.as_str()))
    }

    fn near(&self, id: &str) -> bool {
        let Some(focus) = &self.focus else { return true };
        let linked = |(a, b): &(String, String)| (a == focus && b == id) || (b == focus && a == id);
        id == focus || self.team.wires().iter().any(linked)
    }

    /// Anota o tamanho da mesa e redesenha quando ele muda.
    fn measure(&self, cx: &Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        canvas(
            move |bounds, _, cx| {
                if this.read(cx).bounds != bounds {
                    this.update(cx, |this, cx| (this.bounds = bounds, cx.notify()).1);
                }
            },
            |_, _, _, _| (),
        )
        .absolute()
        .inset_0()
    }
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let measured = self.bounds.size.width > px(0.);
        let cards: Vec<_> = self
            .ids()
            .filter(|_| measured)
            .map(|id| stage_card::view(self, &self.team, id, cx).when(!self.near(id), |d| d.opacity(0.35)))
            .collect();
        let desk = panel(cx)
            .relative()
            .w_full()
            .h_full()
            .min_h(px(MIN_HEIGHT))
            .overflow_hidden()
            .on_mouse_move(cx.listener(|this, event, _, cx| this.drag_to(event, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.release(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.release(cx)))
            .child(self.measure(cx))
            .when(measured, |d| d.child(wires::view(self, &self.team, cx)))
            .child(
                div()
                    .absolute()
                    .left_3()
                    .bottom_2()
                    .child(hud("Arraste os cartões · clique para ver as ligações").text_color(ink.faint)),
            )
            .children(cards);
        div().id("team-desk").size_full().overflow_y_scroll().child(desk)
    }
}
