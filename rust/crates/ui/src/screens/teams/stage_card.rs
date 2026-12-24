//! O cartão de um lugar da mesa: quem é, o que está fazendo agora e o que dá para fazer com ele.

use gpui_kit::{assets::IconName, prelude::FluentBuilder, *};
use vesta_contract::{ai::Mode, teams::*};

use super::stage::{CARD_H, CARD_W, Stage, TalkTo};
use crate::{
    bridge::{ask, notify},
    format::{count, plural},
    kit::{button, hard_shadow, hud, icon_button, pressable},
    paint,
    theme::ActiveInk,
};

pub fn view(stage: &Stage, team: &Team, id: &str, cx: &Context<Stage>) -> Div {
    let ink = cx.ink();
    let center = stage.center(id);
    let member = team.member(id);
    let waiting = team.open_asks().count();
    let state = member.map(|m| team.state_of(m));
    let working = state == Some(MemberState::Working);
    let attention = match member {
        Some(_) => state == Some(MemberState::Waiting),
        None => waiting > 0,
    };
    let name = member.map_or("Você", |m| m.name.as_str()).to_owned();
    let (status, line) = match member {
        Some(m) => {
            let task = team.current_task(&m.id).map(|t| format!("{} · {}", t.id, t.title));
            let line = task.unwrap_or_else(|| match m.last_line.is_empty() {
                true => m.role.clone(),
                false => m.last_line.clone(),
            });
            (state.map_or("", MemberState::label).to_owned(), line)
        }
        None if waiting > 0 => {
            (plural(waiting, "pedido esperando", "pedidos esperando"), "aprova e decide".into())
        }
        None => ("Nada esperando".into(), "aprova e decide".into()),
    };
    let (who, talk) = (id.to_owned(), id.to_owned());
    let talk_label: SharedString = format!("Conversar com {name}").into();
    let talk =
        icon_button(SharedString::from(format!("talk-{id}")), IconName::MessageSquare, "Conversar", cx)
            .aria_label(talk_label)
            .size(px(22.))
            .when(working, |d| d.text_color(ink.paper))
            // Sem isto o clique no botão começaria a arrastar o cartão.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(TalkTo(talk.clone()))));
    let title = div()
        .relative()
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .h(px(26.))
        .when(working, |d| d.bg(ink.ink).text_color(ink.paper))
        .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::BOLD).child(name.clone()))
        .when(member.is_some_and(|m| m.lead), |d| d.child(hud("líder")))
        .when(member.is_some_and(|m| m.mode == Mode::Read), |d| d.child(hud("só lê")))
        .child(talk);
    let meta = member.map(|m| {
        let model = if m.model.is_empty() { m.provider.name() } else { &m.model };
        format!("{model} · {} tokens", count(m.tokens))
    });
    let body = div()
        .flex()
        .flex_col()
        .px_2()
        .py_1()
        .child(hud(status).font_weight(FontWeight::BOLD).text_color(ink.ink))
        .child(div().w_full().truncate().text_xs().text_color(ink.muted).child(line.replace('\n', " ")))
        .children(meta.map(|m| hud(m).truncate().text_color(ink.faint)));
    let selected = stage.focus.as_deref() == Some(id);
    let card = pressable(SharedString::from(format!("card-{id}")), format!("Cartão de {name}"))
        .relative()
        .w(px(CARD_W))
        .h(px(CARD_H))
        .flex()
        .flex_col()
        .overflow_hidden()
        .cursor_grab()
        .bg(ink.paper)
        .border_1()
        .border_color(ink.ink)
        .when(selected, |d| d.border_2())
        .shadow(hard_shadow(if selected { ink.ink } else { ink.line }, 4.))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                this.press(who.clone(), event.position, cx)
            }),
        )
        .when(attention, |d| d.child(paint::hatch(ink.ink).h(px(5.)).w_full().flex_none()))
        .child(title)
        .child(body);
    let ahead = stage.ahead.get(id).copied().unwrap_or(0);
    let merge = member.filter(|_| ahead > 0).map(|m| merge_button(team, m, ahead, cx));
    let ask_button = (member.is_none() && waiting > 0).then(|| {
        button("see-asks", "Ver e responder", true, cx)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|_, _, _, cx| cx.emit(TalkTo(HUMAN.into()))))
    });
    div()
        .absolute()
        .left(center.x - px(CARD_W / 2.))
        .top(center.y - px(CARD_H / 2.))
        .w(px(CARD_W))
        .flex()
        .flex_col()
        .items_center()
        .gap_2()
        .child(card)
        .children(merge)
        .children(ask_button)
}

fn merge_button(team: &Team, member: &Member, ahead: u32, cx: &Context<Stage>) -> Stateful<Div> {
    let ink = cx.ink();
    let (team, id) = (team.id.clone(), member.id.clone());
    let label = format!("Juntar {}", plural(ahead as usize, "commit", "commits"));
    let branch = member.branch.clone().unwrap_or_default();
    div().id(SharedString::from(format!("merge-box-{id}"))).bg(ink.paper).child(
        button(SharedString::from(format!("merge-{id}")), label, true, cx)
            .tooltip(move |window, cx| {
                component::tooltip::Tooltip::new(format!("Juntar {branch} no projeto")).build(window, cx)
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |_, _, _, cx| {
                let merge = MergeBranch { team: team.clone(), member: id.clone() };
                ask(merge, cx, |_, merged, cx| notify(format!("Juntado em {}", merged.into), cx));
            })),
    )
}
