//! `vesta-team`: o chat de um agent de equipe fala com os outros e mexe no quadro. Quem fala é o chat dono do token. As
//! ferramentas só mudam o quadro e as mensagens (nenhum arquivo), por isso valem também em quem só consulta.

use anyhow::Result;
use serde_json::{Value, json};
use vesta_contract::{chat::ChatHead, teams::*};
use vesta_hub::Hub;

use crate::tool::{Tool, flag, need, object, string};

pub fn allows(chat: &ChatHead) -> bool {
    flag(chat, "teamId").is_some() && flag(chat, "memberId").is_some()
}

pub fn tools() -> Vec<Tool> {
    let who = |description: &str| string(description);
    let someone = "Nome de alguém da equipe, ou \"voce\" para a pessoa.";
    let list = vec![
        Tool::new(
            "vesta_team_board",
            "Equipe: mostra o objetivo, quem é quem, o quadro de tarefas e as últimas mensagens.",
            object(json!({}), &[]),
        ),
        Tool::new(
            "vesta_team_send",
            "Equipe: manda uma mensagem para outro agent da equipe (ou para a pessoa, com para=\"voce\"). Quem recebe acorda para ler. Só registra a mensagem no quadro da equipe: não altera arquivos.",
            object(
                json!({
                    "para": who(someone),
                    "texto": string("A mensagem, curta e objetiva."),
                    "tipo": { "type": "string", "enum": ["pergunta", "resposta", "revisao", "tarefa", "sim"],
                        "description": "Opcional: o tipo da mensagem." },
                }),
                &["para", "texto"],
            ),
        ),
        Tool::new(
            "vesta_team_task",
            "Equipe (só o líder): cria uma tarefa no quadro para um agent; ele acorda com ela. Só registra no quadro: não altera arquivos.",
            object(
                json!({
                    "para": who(someone),
                    "titulo": string("O que fazer, em uma linha."),
                    "detalhe": string("Opcional: critérios, arquivos, como saber que terminou."),
                }),
                &["para", "titulo"],
            ),
        ),
        Tool::new(
            "vesta_team_move",
            "Equipe: move uma tarefa no quadro (a_fazer, fazendo, revisao, feito), com uma nota. Para revisão, diga quem revisa em \"para\". Só registra no quadro: não altera arquivos.",
            object(
                json!({
                    "id": string("O id da tarefa, como T3."),
                    "coluna": { "type": "string", "enum": ["a_fazer", "fazendo", "revisao", "feito"] },
                    "nota": string("Opcional: o que foi feito ou por que voltou."),
                    "para": who("Opcional, com coluna revisao: quem revisa."),
                }),
                &["id", "coluna"],
            ),
        ),
    ];
    list.into_iter().map(|t| Tool { read_only: true, ..t }).collect()
}

pub async fn call(hub: &Hub, chat: &ChatHead, name: &str, args: Value) -> Result<Value> {
    let chat = chat.id.clone();
    let optional = |key: &str| args[key].as_str().unwrap_or_default().to_owned();
    let required = |key: &str| need(&args, key).map(str::to_owned);
    match name {
        "vesta_team_board" => hub.ask(TeamBoard { chat }).await,
        "vesta_team_send" => {
            let (to, text) = (required("para")?, required("texto")?);
            hub.ask(TeamSend { chat, to, text, kind: optional("tipo") }).await
        }
        "vesta_team_task" => {
            let (to, title) = (required("para")?, required("titulo")?);
            hub.ask(TeamNewTask { chat, to, title, detail: optional("detalhe") }).await
        }
        _ => {
            let (id, column) = (required("id")?, required("coluna")?);
            let (note, reviewer) = (optional("nota"), optional("para"));
            hub.ask(TeamMoveTask { chat, id, column, note, reviewer }).await
        }
    }
}
