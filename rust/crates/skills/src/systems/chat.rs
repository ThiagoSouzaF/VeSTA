//! Um sistema ligado num chat: o orçamento e o texto que vai antes da mensagem.

use std::{path::Path, sync::Arc};

use anyhow::{Result, bail};
use vesta_contract::{chat::Running, event::Domain, now, systems::*};

use super::runtime;
use crate::Ctx;

/// Fica fora do chat, que é do serviço de chat. `null` guardado quer dizer desligado.
const KIND: &str = "chatSystems";

pub fn current(ctx: &Ctx, chat: &str) -> Result<Option<ChatSystem>> {
    if let Some(saved) = ctx.store.doc::<Option<ChatSystem>>(KIND, chat)? {
        return Ok(saved);
    }
    // Um chat importado do app antigo traz o sistema nele mesmo.
    let extra = ctx.store.chat(chat)?.extra;
    Ok(extra.get("system").and_then(|v| serde_json::from_value(v.clone()).ok()))
}

fn save(ctx: &Ctx, chat: &str, system: &Option<ChatSystem>) -> Result<()> {
    ctx.store.save_doc(KIND, chat, system)
}

pub async fn use_system(ctx: Arc<Ctx>, r: UseSystem) -> Result<Option<ChatSystem>> {
    // Sem serviço de chat (testes) não há resposta em andamento.
    if ctx.hub.ask(Running).await.unwrap_or_default().contains(&r.chat) {
        bail!("Aguarde a resposta terminar para trocar o sistema");
    }
    let _disk = ctx.lock_disk();
    ctx.store.chat(&r.chat)?;
    let system = match r.system {
        None => None,
        Some((id, budget)) => {
            let meta = ctx.systems.must(&id)?;
            if !meta.enabled {
                bail!("Ligue o sistema {} em Skills → Sistemas antes de usar", meta.name);
            }
            ctx.systems.used(&meta.id)?;
            let budget = budget.normalized();
            Some(ChatSystem { id: meta.id, name: meta.name, budget, ..Default::default() })
        }
    };
    save(&ctx, &r.chat, &system)?;
    ctx.changed(Domain::Systems);
    Ok(system)
}

/// O sistema ligado no chat, quando ainda existe e está ligado.
fn active(ctx: &Ctx, chat: &str) -> Result<Option<(ChatSystem, SystemMeta)>> {
    let Some(system) = current(ctx, chat)? else { return Ok(None) };
    Ok(ctx.systems.get(&system.id).filter(|m| m.enabled).map(|meta| (system, meta)))
}

fn brief(meta: &SystemMeta, entry: &str, dir: &Path, budget: Budget, runs: bool) -> String {
    let dir = dir.to_string_lossy().replace('\\', "/");
    let origin = &meta.origin;
    let name = if origin.label.is_empty() { &origin.url } else { &origin.label };
    let mut from = name.clone();
    if !origin.commit.is_empty() {
        from = format!("{from} @{}", origin.commit.chars().take(7).collect::<String>()).trim().to_owned();
    }
    let from = if from.is_empty() { String::new() } else { format!(" ({from})") };
    let programs = if runs {
        "- O comando `100x` já está no PATH desta conversa e guarda os ajustes dele no VeSTA, fora das pastas da pessoa. O juiz do sistema é o `vesta-judge`: outra IA, numa cópia descartável do projeto. Não instale nada do sistema nem mude esses ajustes."
    } else {
        "- O VeSTA não roda programas deste sistema: se uma skill pedir um comando dele que não existe aqui, faça a parte que der sem ele e diga o que ficou de fora."
    };
    let skills: Vec<String> = meta.skills.iter().map(|s| format!("/{}", s.name)).collect();
    [
        format!("<sistema nome=\"{}\">", meta.name),
        format!("Esta conversa usa o Skill System \"{}\"{from}. O VeSTA é o app de desktop em que a pessoa conversa com você: ele reúne Claude Code, Codex, OpenCode e Drael com uma memória compartilhada. O sistema é um conjunto de skills que trabalham juntas, de um repositório separado, guardado pelo VeSTA em {dir}.", meta.name),
        format!("- Cada skill do sistema está em {dir}/skills/<nome>/SKILL.md, com os arquivos dela ao lado. Leia a de uma etapa quando chegar nela. A de entrada vai inteira abaixo."),
        programs.to_owned(),
        "- As instruções da pessoa, do projeto (CLAUDE.md, AGENTS.md) e do VeSTA vêm antes das do sistema.".into(),
        "- Ao começar cada etapa do trabalho, escreva uma linha sozinha \"Etapa: <nome curto>\", para a pessoa acompanhar.".into(),
        format!("- Orçamento: {}. Gaste com o que importa para o objetivo.", budget.text()),
        format!("Skills do sistema: {}.", skills.join(", ")),
        format!("<skill-de-entrada nome=\"{}\">", meta.entry),
        entry.trim().to_owned(),
        "</skill-de-entrada>".into(),
        "</sistema>".into(),
    ]
    .join("\n")
}

/// Começo de um turno: recusa se o orçamento acabou; senão o relógio começa.
pub async fn context(ctx: Arc<Ctx>, SystemFor { chat }: SystemFor) -> Result<Option<SystemContext>> {
    let (system, meta) = {
        let _disk = ctx.lock_disk();
        let Some((mut system, meta)) = active(&ctx, &chat)? else { return Ok(None) };
        if let Some(why) = system.over_at(now()) {
            bail!("{} Aumente o orçamento ou desligue o sistema.", why.message());
        }
        if system.started_at == 0 {
            system.started_at = now();
        }
        system.over = None;
        save(&ctx, &chat, &Some(system.clone()))?;
        (system, meta)
    };
    let dir = ctx.systems.dir(&meta.id);
    let entry = ctx.systems.read_skill(&meta.id, &meta.entry)?;
    let head = ctx.store.chat(&chat)?;
    Ok(Some(SystemContext {
        env: runtime::chat_env(&ctx, &meta, &head).await,
        preamble: brief(&meta, &entry, &dir, system.budget, runtime::runs(&ctx, &meta)),
        dir: dir.to_string_lossy().into_owned(),
        ms_left: system.ms_left(now()),
        budget: system.budget,
        id: meta.id,
        name: meta.name,
    }))
}

pub fn spent(ctx: &Ctx, SystemSpent { chat, tokens }: SystemSpent) -> Result<Option<BudgetOver>> {
    let _disk = ctx.lock_disk();
    let Some((mut system, _)) = active(ctx, &chat)? else { return Ok(None) };
    system.tokens = system.tokens.saturating_add(tokens);
    system.over = system.over_at(now());
    let over = system.over;
    save(ctx, &chat, &Some(system))?;
    Ok(over)
}
