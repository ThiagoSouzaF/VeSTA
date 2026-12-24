//! O chat da quest vê a quest inteira em toda mensagem: situação, etapas e um trecho do chat de cada uma.

use vesta_contract::{chat::Role, quests::*};
use vesta_store::Store;

use crate::model::clip;

const PER_STEP: usize = 1500;
const MAX: usize = 24_000;
/// Quantas mensagens do fim de um chat de etapa olhar atrás da última resposta.
const RECENT: usize = 6;

const TOOLS: &str = "## Suas ferramentas (servidor MCP \"vesta-quest\", só desta quest)
- quest_get: estado completo (etapas, IA/modelo/modo, dependências, resultados, diário).
- chat_read(stepId | chatId, desde?, deslocamento?, limite?): histórico COMPLETO do chat de uma etapa, em páginas, com comandos, subagentes e atividades resumidos. Use quando a pessoa perguntar o que uma etapa respondeu; o trecho em cada etapa abaixo é só um resumo cortado.
- chat_send(stepId, mensagem): envia uma mensagem ao chat de uma etapa (falha se ele estiver respondendo).
- activity_get: tarefas em andamento nos chats da quest (comandos, subagentes, segundo plano). task_stop(chatId, taskId) encerra uma delas; chat_stop(stepId) interrompe a resposta de uma etapa.
- step_update(stepId, provider?, model?, mode?, title?, instructions?, dependsOn?), step_add(...), step_remove(stepId): editam o plano; só etapas pendentes ou com problema podem ser alteradas, e só pendentes removidas. step_retry(stepId), step_skip(stepId).
- quest_start, quest_pause, quest_resume: controlam a quest.
Você pode reorganizar a quest (trocar a IA de uma etapa, ajustar instruções, adicionar, remover, tentar de novo ou pular etapas) quando a pessoa pedir; sem pedido, só sugira. Depois de agir, confirme o que mudou com quest_get e diga em uma frase.";

/// Título do chat da etapa e a última resposta dele.
fn step_chat(store: &Store, id: &str) -> Option<(String, String)> {
    let title = store.chat(id).ok()?.title;
    let messages = store.messages(id, None, RECENT).ok()?.messages;
    let reply = messages
        .iter()
        .rev()
        .filter(|m| m.role == Role::Assistant)
        .find_map(|m| if m.text.is_empty() { m.error.clone() } else { Some(m.text.clone()) });
    Some((title, clip(reply.unwrap_or_default().trim(), PER_STEP, true)))
}

fn step_block(store: &Store, step: &Step) -> String {
    let chat = step.chat_id.as_deref().and_then(|id| step_chat(store, id));
    let review = if step.kind == StepKind::Review { " (revisão)" } else { "" };
    let mut info = format!("IA: {}", step.provider.id());
    if !step.model.is_empty() {
        info += &format!(" ({})", step.model);
    }
    info += &format!(" · {}", step.status.name());
    if step.attempts > 1 {
        info += &format!(" · {} tentativas", step.attempts);
    }
    if !step.depends_on.is_empty() {
        info += &format!(" · depende de {}", step.depends_on.join(", "));
    }
    let mut lines = vec![format!("### {} · {}{review}", step.id, step.title)];
    if let Some((title, _)) = &chat {
        info += &format!(" · chat \"{title}\"");
    }
    lines.push(info);
    if !step.result.is_empty() {
        lines.push(format!("Resultado: {}", step.result));
    }
    if let Some((_, reply)) = chat
        && !reply.is_empty()
        && reply != step.result
    {
        lines.push(format!("Última resposta no chat da etapa (trecho):\n{reply}"));
    }
    lines.join("\n")
}

pub fn lead_brief(store: &Store, q: &Quest) -> String {
    let p = q.progress();
    let mut situation = format!("## Situação: {} · {}/{} etapas", q.status.name(), p.done, p.total);
    if p.running > 0 {
        situation += &format!(" · {} rodando", p.running);
    }
    if p.errors > 0 {
        situation += &format!(" · {} com problema", p.errors);
    }
    let steps: Vec<String> = q.steps.iter().map(|s| step_block(store, s)).collect();
    let steps = if steps.is_empty() { "Ainda não há plano.".into() } else { steps.join("\n\n") };
    let mut blocks = vec![
        format!(
            "Este é o chat da quest \"{}\" no VeSTA. Você acompanha a quest para a pessoa: explica o andamento, resume e compara as conversas das etapas, aponta problemas e sugere o que fazer (tentar de novo, pular, ajustar o plano). As etapas rodam em chats próprios; não refaça o trabalho delas aqui a menos que a pessoa peça. Você não edita arquivos do projeto.",
            q.title
        ),
        TOOLS.into(),
        format!("## Objetivo\n{}", q.goal),
    ];
    if !q.guidelines.is_empty() {
        blocks.push(format!("## Diretrizes\n{}", q.guidelines));
    }
    blocks.extend([situation, format!("## Etapas\n{steps}")]);
    if !q.summary.is_empty() {
        blocks.push(format!("## Resumo final\n{}", q.summary));
    }
    if !q.log.is_empty() {
        let recent = &q.log[q.log.len().saturating_sub(10)..];
        let lines: Vec<String> = recent.iter().map(|e| format!("- {}", e.text)).collect();
        blocks.push(format!("## Diário (mais recentes)\n{}", lines.join("\n")));
    }
    clip(&blocks.join("\n\n"), MAX, false)
}
