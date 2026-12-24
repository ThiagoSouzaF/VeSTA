//! Os fios da mesa: quem conversa com quem.

use gpui_kit::*;
use vesta_contract::teams::Team;

use super::stage::Stage;
use crate::theme::ActiveInk;

struct Wire {
    from: gpui_kit::Point<Pixels>,
    to: gpui_kit::Point<Pixels>,
    color: Hsla,
    width: f32,
}

/// Forte quando um dos dois está trabalhando; apagado quando o destaque está em outro cartão.
pub fn view(stage: &Stage, team: &Team, cx: &App) -> impl IntoElement {
    let ink = cx.ink();
    let busy = |id: &str| team.member(id).is_some_and(|m| m.busy);
    let wires: Vec<Wire> = team
        .wires()
        .iter()
        .map(|(a, b)| {
            let live = busy(a) || busy(b);
            let focus = stage.focus.as_deref();
            let off = focus.is_some_and(|f| f != a && f != b);
            let chosen = focus.is_some() && !off;
            Wire {
                from: stage.center(a),
                to: stage.center(b),
                color: match (off, live || chosen) {
                    (true, _) => ink.border,
                    (false, true) => ink.ink,
                    (false, false) => ink.line,
                },
                width: if live && !off { 3. } else { 1.5 },
            }
        })
        .collect();
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            for wire in &wires {
                let (from, to) = (bounds.origin + wire.from, bounds.origin + wire.to);
                let mut path = PathBuilder::stroke(px(wire.width));
                path.move_to(from);
                let (a, b) = handles(from, to);
                path.cubic_bezier_to(to, a, b);
                if let Ok(path) = path.build() {
                    window.paint_path(path, wire.color);
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

/// O fio sai na vertical quando os cartões estão mais um sobre o outro que lado a lado.
fn handles(
    from: gpui_kit::Point<Pixels>,
    to: gpui_kit::Point<Pixels>,
) -> (gpui_kit::Point<Pixels>, gpui_kit::Point<Pixels>) {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    if f32::from(dy).abs() > f32::from(dx).abs() * 0.6 {
        (point(from.x, from.y + dy * 0.5), point(to.x, to.y - dy * 0.5))
    } else {
        (point(from.x + dx * 0.5, from.y), point(to.x - dx * 0.5, to.y))
    }
}
