//! O que um agent recebe: o texto de cada turno e o quadro, como a ferramenta o devolve.

use chrono::{Local, TimeZone};
use serde_json::{Value, json};
use vesta_contract::{ai::Mode, teams::*};

fn hhmm(at: i64) -> String {
    Local.timestamp_millis_opt(at).single().map(|t| t.format("%H:%M").to_string()).unwrap_or_default()
}

pub fn board(team: &Team) -> Value {
    let members: Vec<Value> = team
        .members
        .iter()
        .map(|m| {
            json!({ "nome": m.name, "papel": m.role, "lider": m.lead, "ia": m.provider, "modo": m.mode,
                "pasta": m.workdir, "branch": m.branch, "ocupado": m.busy })
        })
        .collect();
    let tasks: Vec<Value> = team
        .tasks
        .iter()
        .map(|t| {
            json!({ "id": t.id, "titulo": t.title, "detalhe": t.detail, "com": team.name_of(&t.assignee),
                "coluna": t.column.label(), "nota": t.note })
        })
        .collect();
    let recent = team.messages.len().saturating_sub(20);
    let name = |id: &Option<String>| id.as_deref().map_or("", |id| team.name_of(id)).to_owned();
    let messages: Vec<Value> = team.messages[recent..]
        .iter()
        .map(|m| {
            json!({ "hora": hhmm(m.at), "de": name(&m.from), "para": name(&m.to), "tipo": m.kind.label(),
                "texto": m.text })
        })
        .collect();
    json!({ "objetivo": team.goal, "membros": members, "tarefas": tasks, "mensagens": messages })
}

/// Sem ferramentas lá: linhas de ação no fim da resposta.
fn remote_tools(is_lead: bool) -> String {
    let task = if is_lead {
        "\nvesta_team_task {\"para\":\"Dev\",\"titulo\":\"...\",\"detalhe\":\"...\"} (criar uma tarefa para um agent)"
    } else {
        ""
    };
    format!(
        "Para falar com a equipe, termine a resposta com linhas de ação, uma por linha, cada uma com o nome e um JSON \
         numa linha só. O VeSTA leva cada uma pela conexão SSH:\n\
         vesta_team_send {{\"para\":\"Líder\",\"tipo\":\"resposta\",\"texto\":\"...\"}} (para um agent pelo nome, ou \"voce\" \
         para a pessoa; tipo: pergunta, resposta, revisao, tarefa ou sim){task}\n\
         vesta_team_move {{\"id\":\"T1\",\"coluna\":\"revisao\",\"para\":\"Revisor\",\"nota\":\"...\"}} (fazendo, revisao, feito; \
         ou a_fazer com o motivo)\n\
         O quadro, as tarefas e as últimas mensagens estão no fim deste pedido."
    )
}

/// Quem é, a equipe, onde trabalha, como falar e o que há de novo. `remote`: o nome da VPS em que ele roda.
pub fn turn(team: &Team, member: &Member, project: &str, remote: Option<&str>) -> String {
    let is_lead = team.lead().is_some_and(|lead| lead.id == member.id);
    let project = if project.is_empty() { "escolhido" } else { project };
    let mut roster: Vec<String> = team
        .members
        .iter()
        .map(|m| {
            let lead = if m.lead { " (líder)" } else { "" };
            let you = if m.id == member.id { " ← você" } else { "" };
            format!("- {}{lead}: {}{you}", m.name, m.role)
        })
        .collect();
    roster.push(
        "- Você (a pessoa, nas ferramentas \"voce\"): aprova juntar branches e publicar; responde quando perguntada."
            .into(),
    );
    let mut lines = vec![
        format!(
            "Você é {} ({}) na equipe \"{}\" do VeSTA, no projeto {project}.",
            member.name, member.role, team.name
        ),
        format!("Objetivo da equipe: {}", team.goal),
    ];
    if !team.context.is_empty() {
        lines.push(format!("Contexto da equipe (vale para todos):\n{}", team.context));
    }
    lines.push(format!("A equipe:\n{}", roster.join("\n")));
    if !member.soul.is_empty() {
        lines.push(format!("Quem você é e como trabalha (siga sempre):\n{}", member.soul));
    }
    lines.push(match (&member.mode, &member.branch, &member.workdir) {
        _ if remote.is_some() => {
            let place = remote.unwrap_or_default();
            let read = match member.mode {
                Mode::Read => " Você só lê e roda comandos de leitura (modo consulta).",
                _ => "",
            };
            format!(
                "Você roda em {place}, numa pasta só sua lá, que fica de um turno para o outro. O projeto está no PC \
                 da pessoa: você não vê os arquivos dele, então trabalhe na sua pasta e conte nas mensagens o que fez \
                 e o que achou.{read}"
            )
        }
        (Mode::Read, ..) => "Você só lê arquivos e roda comandos de leitura (modo consulta). Para ver o trabalho de \
            outro agent, leia a pasta dele (o quadro mostra as pastas)."
            .into(),
        (_, Some(branch), Some(dir)) => format!(
            "Sua pasta é {dir}, na branch {branch}. Trabalhe só nela, faça commits pequenos nessa branch e nunca faça \
             push, merge, rebase nem troque de branch: juntar é com a pessoa."
        ),
        _ => "Você trabalha na pasta do projeto, junto com a equipe: mexa só nos arquivos da sua tarefa e não faça \
            commits sem a tarefa pedir."
            .into(),
    });
    let create = if is_lead { "vesta_team_task (criar uma tarefa para um agent) " } else { "" };
    lines.push(match remote {
        Some(_) => remote_tools(is_lead),
        None => format!(
        "Para falar com a equipe use as ferramentas do servidor vesta-team: vesta_team_board (o quadro, as tarefas, as \
         pastas e as últimas mensagens), vesta_team_send (mandar uma mensagem a um agent pelo nome, ou à pessoa com \
         para=\"voce\"; tipo: pergunta, resposta, revisao, tarefa ou sim), {create}e vesta_team_move (mover uma \
         tarefa: fazendo, revisao, feito; ou de volta para a_fazer com o motivo). Elas não alteram arquivos e \
         funcionam em qualquer modo."
        ),
    });
    lines.push(
        "Regras: fale só quando precisar (não mande mensagem só para agradecer ou confirmar). Quem recebe uma mensagem \
         acorda para responder, então seja direto. Ao terminar uma tarefa, mova para revisão e avise quem revisa. Peça \
         o sim da pessoa (para=\"voce\", tipo \"sim\") antes de juntar branches ou publicar qualquer coisa. Termine \
         cada turno com uma linha curta do que fez."
            .into(),
    );
    if is_lead && member.turns == 0 {
        lines.push(
            "Primeiro turno: leia o projeto o bastante para planejar, quebre o objetivo em poucas tarefas (uma por \
             agent, pelo papel de cada um) com vesta_team_task e acompanhe. Você não implementa: distribui, responde \
             dúvidas, confere as revisões e, no fim, pede o sim da pessoa para juntar."
                .into(),
        );
    }
    let inbox: Vec<String> = team
        .inbox(&member.id)
        .map(|m| {
            let from = m.from.as_deref().map_or("", |id| team.name_of(id));
            format!("- [{}] {from} ({}): {}", hhmm(m.at), m.kind.label(), m.text)
        })
        .collect();
    lines.push(if inbox.is_empty() {
        "Nenhuma mensagem nova.".into()
    } else {
        format!("Mensagens novas para você:\n{}", inbox.join("\n"))
    });
    let tasks: Vec<String> = team
        .tasks_of(&member.id)
        .map(|t| {
            let detail = if t.detail.is_empty() { String::new() } else { format!(": {}", t.detail) };
            let note = if t.note.is_empty() { String::new() } else { format!(" (nota: {})", t.note) };
            format!("- {} [{}] {}{detail}{note}", t.id, t.column.label(), t.title)
        })
        .collect();
    lines.push(if tasks.is_empty() {
        "Nenhuma tarefa sua aberta.".into()
    } else {
        format!("Suas tarefas:\n{}", tasks.join("\n"))
    });
    lines.join("\n\n")
}
