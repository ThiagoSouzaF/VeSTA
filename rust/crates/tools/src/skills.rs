//! `vesta-skills`: a biblioteca de skills do VeSTA para qualquer IA. O chat conhece só o catálogo; o texto de uma skill
//! é lido quando precisa, e os arquivos de apoio um por vez. Todas as ferramentas só leem. Um chat de refino também
//! recebe `vesta_refine_context` e `vesta_refine_propose` (guardar a proposta não muda nada em uso).

use anyhow::{Context, Result};
use serde_json::{Value, json};
use vesta_contract::{chat::ChatHead, refine::*, skills::*};
use vesta_hub::Hub;

use crate::tool::{Tool, flag, need, object, string};

const MAX_QUERY: usize = 120;

pub async fn allows(hub: &Hub, chat: &ChatHead) -> bool {
    // O chat de refino tem as ferramentas mesmo sem nenhuma skill ligada.
    if flag(chat, "refine").is_some() {
        return true;
    }
    if flag(chat, "skillDraft").is_some() || chat.extra.get("skills") == Some(&false.into()) {
        return false;
    }
    hub.ask(SkillsFor { chat: chat.id.clone() }).await.is_ok_and(|brief| brief.enabled)
}

pub async fn hint(hub: &Hub, chat: &ChatHead) -> Option<String> {
    let brief = hub.ask(SkillsFor { chat: chat.id.clone() }).await.ok()?;
    Some(brief.preamble).filter(|p| !p.is_empty())
}

pub fn tools(chat: &ChatHead) -> Vec<Tool> {
    let name = || string("Nome da skill (o que vem depois da \"/\").");
    let ia = json!({ "type": "string", "enum": ["vesta", "claude", "codex"],
        "description": "Opcional: onde procurar." });
    let mut list = vec![
        Tool::new(
            "vesta_skills_list",
            "Lista as skills ligadas no VeSTA para esta IA: nome, descrição e quando usar.",
            object(json!({}), &[]),
        ),
        Tool::new(
            "vesta_skill_load",
            "Carrega o texto completo de uma skill do VeSTA (e a lista dos arquivos de apoio). Use quando o pedido combinar com a skill.",
            object(json!({ "name": name() }), &["name"]),
        ),
        Tool::new(
            "vesta_skill_find",
            "Procura uma skill pelo nome na biblioteca do VeSTA e nas IAs instaladas (Claude Code, Codex) e devolve o SKILL.md inteiro, de onde vem e os arquivos de apoio. Use para explicar ou comparar uma skill.",
            object(json!({ "name": string("Nome (ou parte do nome) da skill."), "ia": ia }), &["name"]),
        ),
        Tool::new(
            "vesta_skill_file",
            "Lê um arquivo de apoio de uma skill do VeSTA (referências, exemplos). Scripts só rodam se a pessoa permitir.",
            object(
                json!({ "name": name(), "path": string("Caminho relativo, como aparece na lista.") }),
                &["name", "path"],
            ),
        ),
    ];
    if flag(chat, "refine").is_some() {
        list.extend(refine_tools());
    }
    list.into_iter().map(|t| Tool { read_only: true, ..t }).collect()
}

fn refine_tools() -> [Tool; 2] {
    let text = |description: &str| string(description);
    let test = object(
        json!({ "pedido": text("Um pedido realista que a skill deve atender."),
            "esperado": text("O que uma boa resposta faz.") }),
        &["pedido"],
    );
    [
        Tool::new(
            "vesta_refine_context",
            "Refino: devolve o texto em uso da skill ou do agent que este chat refina, a proposta que espera e a evidência de uso atualizada.",
            object(json!({}), &[]),
        ),
        Tool::new(
            "vesta_refine_propose",
            "Refino: guarda a sua proposta para a skill ou o agent deste chat. Só leitura: não altera arquivos nem nada em uso, então funciona no modo de consulta (plano). Nada muda até a pessoa aplicar; cada chamada substitui a proposta anterior. Skill: \"texto\" com o SKILL.md completo (com frontmatter). Agent: \"pedido\" com a tarefa completa e, se quiser, \"licoes\" com a lista nova de lições aprovadas.",
            object(
                json!({
                    "texto": text("Skill: o SKILL.md completo, com o frontmatter (name e description)."),
                    "pedido": text("Agent: a tarefa completa, como vai em cada execução."),
                    "licoes": { "type": "array", "items": { "type": "string" },
                        "description": "Agent (opcional): a lista nova de lições aprovadas; substitui a atual." },
                    "mudancas": { "type": "array", "items": { "type": "string" },
                        "description": "O que mudou e por quê, uma linha por mudança." },
                    "testes": { "type": "array", "items": test,
                        "description": "Skill (opcional, até 3): pedidos de teste. O VeSTA roda a versão em uso e a proposta com eles e compara." },
                }),
                &["mudancas"],
            ),
        ),
    ]
}

/// As skills ligadas que valem para a IA do chat, menos as que ela já tem por conta própria.
async fn usable(hub: &Hub, chat: &ChatHead) -> Result<Vec<SkillMeta>> {
    let native = hub.ask(NativeSkills).await?;
    let own = |name: &str| native.iter().any(|n| n.provider == chat.provider && n.name == name);
    let mut skills = hub.ask(Skills).await?.skills;
    skills.retain(|s| {
        s.enabled && s.compat.get(chat.provider.id()).is_some_and(|c| c == "ok") && !own(&s.name)
    });
    Ok(skills)
}

async fn allowed(hub: &Hub, chat: &ChatHead, args: &Value) -> Result<String> {
    let name = need(args, "name")?;
    let skill = usable(hub, chat).await?.into_iter().find(|s| s.name == name);
    Ok(skill.with_context(|| format!("Skill não disponível para esta IA: {name}"))?.name)
}

pub async fn call(hub: &Hub, chat: &ChatHead, name: &str, args: Value) -> Result<Value> {
    match name {
        "vesta_refine_context" => {
            let info = hub.ask(RefineContext { chat: chat.id.clone() }).await?;
            Ok(serde_json::to_value(info)?)
        }
        "vesta_refine_propose" => {
            let proposed = hub.ask(ProposeRefine { chat: chat.id.clone(), args }).await?;
            Ok(serde_json::to_value(proposed)?)
        }
        "vesta_skills_list" => {
            let list: Vec<Value> = usable(hub, chat)
                .await?
                .into_iter()
                .map(|s| {
                    let when = if s.mode == SkillMode::Slash {
                        format!("só com /{}", s.name)
                    } else {
                        "a IA decide".into()
                    };
                    json!({ "name": s.name, "description": s.description, "quando": when })
                })
                .collect();
            Ok(json!(list))
        }
        "vesta_skill_load" => {
            let skill = allowed(hub, chat, &args).await?;
            let detail = hub.ask(ReadSkill(skill.clone())).await?;
            let files: Vec<String> = detail.files.into_iter().map(|f| f.path).collect();
            Ok(json!({ "name": skill, "text": detail.text, "files": files }))
        }
        "vesta_skill_find" => {
            let query = need(&args, "name")?.chars().take(MAX_QUERY).collect();
            let ai = args["ia"].as_str().unwrap_or_default().into();
            let found = hub.ask(FindSkill { query, ai }).await?;
            if found.is_empty() {
                let hint = "Nenhuma skill com esse nome. Confira o nome na tela Skills.";
                return Ok(json!({ "encontrado": false, "dica": hint }));
            }
            Ok(serde_json::to_value(found)?)
        }
        _ => {
            let skill = allowed(hub, chat, &args).await?;
            let path = need(&args, "path")?.to_owned();
            let text = hub.ask(ReadSkillFile { name: skill.clone(), path: path.clone() }).await?;
            Ok(json!({ "name": skill, "path": path, "text": text }))
        }
    }
}
