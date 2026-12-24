//! Os pedidos das equipes: os da tela e os das ferramentas `vesta_team_*`.

use std::collections::BTreeMap;

use serde_json::Value;

use super::*;
use crate::request;

/// Todas as equipes, a mais nova primeiro. Mudanças chegam por `Event::Changed(Domain::Teams)`.
pub struct Teams;
/// Sem `id` cria; com `id` muda o que a pessoa edita (só com todos parados).
pub struct SaveTeam {
    pub id: Option<String>,
    pub input: TeamInput,
}
/// Cartões arrastados na mesa; a chave [`HUMAN`] é o da pessoa.
pub struct PlaceTeamCards {
    pub team: String,
    pub positions: BTreeMap<String, Point>,
}
/// Os chats voltam para Conversas, as cópias dos agents somem e as branches ficam no projeto.
pub struct DeleteTeam(pub String);
/// Começa ou retoma.
pub struct StartTeam(pub String);
/// Quem está trabalhando termina o turno; ninguém novo começa.
pub struct PauseTeam(pub String);
/// Interrompe os turnos.
pub struct StopTeam(pub String);
pub struct AnswerAsk {
    pub team: String,
    pub ask: String,
    pub text: String,
    /// Preenchido pelos botões Aceitar e Recusar.
    pub decision: Option<AskDecision>,
}
/// Um pedido da pessoa para um agent.
pub struct SayToMember {
    pub team: String,
    pub member: String,
    pub text: String,
}
/// Junta a branch de um agent na branch do projeto, com o clique da pessoa.
pub struct MergeBranch {
    pub team: String,
    pub member: String,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Merged {
    pub into: String,
    pub output: String,
}
/// Quantos commits cada agent tem que o projeto ainda não tem.
pub struct TeamBranches(pub String);

/// Um cenário pronto.
pub struct SetScenePreset {
    pub team: String,
    pub preset: String,
}
/// Guarda uma cena própria da equipe (um documento HTML autocontido).
pub struct SaveTeamScene {
    pub team: String,
    pub html: String,
    pub name: String,
    pub prompt: String,
    pub provider: String,
    pub model: String,
}
pub struct ToggleTeamVisual {
    pub team: String,
    pub enabled: bool,
}
pub struct ClearTeamVisual(pub String);
/// O documento da cena própria da equipe; `None` quando não há.
pub struct TeamScene(pub String);

// As ferramentas `vesta_team_*`. O chat diz quem está falando; a resposta é o que a IA lê.

pub struct TeamBoard {
    pub chat: String,
}
pub struct TeamSend {
    pub chat: String,
    pub to: String,
    pub text: String,
    /// `pergunta`, `resposta`, `revisao`, `tarefa` ou `sim`.
    pub kind: String,
}
pub struct TeamNewTask {
    pub chat: String,
    pub to: String,
    pub title: String,
    pub detail: String,
}
pub struct TeamMoveTask {
    pub chat: String,
    pub id: String,
    pub column: String,
    pub note: String,
    /// Quem revisa; vazio quando não se aplica.
    pub reviewer: String,
}

request! {
    Teams => Vec<Team>;
    SaveTeam => Team;
    PlaceTeamCards => Team;
    DeleteTeam => ();
    StartTeam => Team;
    PauseTeam => Team;
    StopTeam => Team;
    AnswerAsk => Team;
    SayToMember => Team;
    MergeBranch => Merged;
    TeamBranches => BTreeMap<String, u32>;
    SetScenePreset => Team;
    SaveTeamScene => Team;
    ToggleTeamVisual => Team;
    ClearTeamVisual => Team;
    TeamScene => Option<String>;
    TeamBoard => Value;
    TeamSend => Value;
    TeamNewTask => Value;
    TeamMoveTask => Value;
}
