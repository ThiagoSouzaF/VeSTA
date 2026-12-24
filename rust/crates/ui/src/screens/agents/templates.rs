//! Os pontos de partida de um agent novo.

use vesta_contract::{
    agents::{AgentInput, Schedule, ScheduleKind},
    ai::Mode,
};

fn schedule(kind: ScheduleKind, time: &str, days: Vec<u8>) -> Schedule {
    Schedule { kind, time: time.into(), days, hours: 4 }
}

/// Um agent em branco: dias úteis de manhã, só lendo.
pub(super) fn blank() -> AgentInput {
    AgentInput {
        mode: Mode::Read,
        schedule: schedule(ScheduleKind::Weekdays, "08:30", Vec::new()),
        ..Default::default()
    }
}

pub(super) fn templates() -> [AgentInput; 3] {
    let start = |name: &str, mode, schedule, prompt: &str| AgentInput {
        name: name.into(),
        prompt: prompt.into(),
        mode,
        schedule,
        ..blank()
    };
    [
        start(
            "Bom dia do projeto",
            Mode::Read,
            schedule(ScheduleKind::Weekdays, "08:30", Vec::new()),
            "Leia as mudanças de ontem e o que ficou pendente na memória deste projeto. Resuma em até 5 linhas o que fazer primeiro hoje.",
        ),
        start(
            "Testes de toda noite",
            Mode::Ask,
            schedule(ScheduleKind::Daily, "22:00", Vec::new()),
            "Rode os testes do projeto. Se algo falhar, ache a causa sem mudar código e diga o arquivo, o motivo e a correção sugerida.",
        ),
        start(
            "Faxina da memória",
            Mode::Read,
            schedule(ScheduleKind::Weekly, "20:00", vec![0]),
            "Procure na memória páginas repetidas, vencidas ou que se contradizem. Liste o que unir ou apagar, com o motivo. Não apague nada.",
        ),
    ]
}
