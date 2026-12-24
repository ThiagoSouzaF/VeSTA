//! Os nomes e marcas que a lista e a equipe aberta repetem.

use gpui_kit::*;
use vesta_contract::teams::{Team, TeamStatus};

use crate::kit::tag;

pub fn status(status: TeamStatus) -> &'static str {
    match status {
        TeamStatus::Idle => "Nova",
        TeamStatus::Running => "Trabalhando",
        TeamStatus::Paused => "Pausada",
        TeamStatus::Stopped => "Parada",
    }
}

pub fn status_tag(team: &Team, cx: &App) -> Div {
    tag(status(team.status), team.status == TeamStatus::Running, cx)
}

/// O nome de quem mandou; sem remetente é o próprio VeSTA.
pub fn sender<'a>(team: &'a Team, from: Option<&'a str>) -> &'a str {
    from.map_or("VeSTA", |id| team.name_of(id))
}
