//! O que vai para um chat: o catálogo das skills "A IA decide" e a skill inteira quando a pessoa digita "/nome".

use std::{collections::HashSet, sync::LazyLock};

use anyhow::Result;
use regex::Regex;
use vesta_contract::{
    ai::Provider,
    chat::{Activity, ChatHead, TaskStatus},
    event::Domain,
    skills::*,
};

use crate::{Ctx, format};

const CATALOG_DESC: usize = 180;

static MENTION_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(^|\s)/[a-z0-9-]+").expect("regex fixa"));

/// As skills que a IA do chat pode usar: a que ela já tem por conta própria fica de fora do catálogo.
fn usable(ctx: &Ctx, provider: Provider) -> Vec<SkillMeta> {
    let native = ctx.native();
    let own: HashSet<&str> =
        native.iter().filter(|s| s.provider == provider).map(|s| s.name.as_str()).collect();
    let fits = |s: &SkillMeta| {
        s.enabled && s.compat.get(provider.id()).is_some_and(|c| c == "ok") && !own.contains(s.name.as_str())
    };
    ctx.library.list().into_iter().filter(fits).collect()
}

/// Um agent pode trabalhar sem skills, e um chat de refino não as recebe.
fn without_skills(chat: &ChatHead) -> bool {
    chat.extra.get("skills") == Some(&false.into())
        || chat.extra.get("refine").is_some_and(|v| !v.is_null() && v != false)
}

pub fn brief(ctx: &Ctx, SkillsFor { chat }: SkillsFor) -> Result<SkillBrief> {
    let head = ctx.store.chat(&chat)?;
    let enabled = ctx.library.list().iter().any(|s| s.enabled);
    if !enabled || without_skills(&head) {
        return Ok(SkillBrief { enabled, preamble: String::new() });
    }
    let lines: Vec<String> = usable(ctx, head.provider)
        .iter()
        .filter(|s| s.mode == SkillMode::Auto)
        .map(|s| {
            let text = s.description.split_whitespace().collect::<Vec<_>>().join(" ");
            let cut = if text.chars().count() > CATALOG_DESC {
                format!("{}…", format::clip(&text, CATALOG_DESC - 1))
            } else {
                text
            };
            format!("- {}: {cut}", s.name)
        })
        .collect();
    let preamble = if lines.is_empty() {
        String::new()
    } else {
        format!(
            "Skills do VeSTA (ferramenta vesta_skill_load do servidor vesta-skills): quando o pedido combinar com uma delas, carregue-a antes de seguir e siga o que ela diz. Não carregue sem motivo.\n{}",
            lines.join("\n")
        )
    };
    Ok(SkillBrief { enabled, preamble })
}

/// O pedido da pessoa vem primeiro, inteiro; depois cada skill, inteira.
pub fn expand(ctx: &Ctx, ExpandSkills { chat, text }: ExpandSkills) -> Result<Expanded> {
    let _disk = ctx.lock_disk();
    let names = mentions(&text, |n| ctx.library.get(n).is_some_and(|s| s.enabled));
    if names.is_empty() {
        return Ok(Expanded { text, ..Default::default() });
    }
    let provider = ctx.store.chat(&chat)?.provider;
    let list = names.iter().map(|n| format!("/{n}")).collect::<Vec<_>>().join(", ");
    let one = names.len() == 1;
    let request = if !MENTION_TOKEN.replace_all(&text, " ").trim().is_empty() {
        text.trim()
    } else if one {
        "aplique esta skill agora."
    } else {
        "aplique estas skills agora."
    };
    let (called, of) = if one { ("a skill", "da skill") } else { ("as skills", "de cada uma, juntas") };
    let mut blocks = vec![
        format!(
            "A pessoa chamou {called} {list} do VeSTA no pedido abaixo. Siga as instruções completas {of} e atenda também a tudo o que o pedido diz. Quando o pedido for mais específico que a skill (uma branch, um arquivo, um formato, um limite), vale o pedido."
        ),
        format!("Pedido da pessoa:\n{request}"),
    ];
    let mut notes = Vec::new();
    for name in &names {
        let skill = ctx.library.read(name)?;
        ctx.library.used(name, &chat)?;
        let mut block = format!("<skill nome=\"{name}\">\n{}\n</skill>", format::parse(&skill.text).body);
        if !skill.files.is_empty() {
            let files: Vec<&str> = skill.files.iter().map(|f| f.path.as_str()).collect();
            block.push_str(&format!(
                "\nArquivos de apoio de /{name} (leia com vesta_skill_file, se precisar): {}",
                files.join(", ")
            ));
        }
        blocks.push(block);
        let warning = match skill.meta.compat.get(provider.id()) {
            Some(c) if c != "ok" => format!(". Atenção: {c}"),
            _ => String::new(),
        };
        notes.push(Activity {
            kind: Some("skill".into()),
            label: format!("Skill /{name} carregada"),
            detail: Some(format!("~{} tokens{warning}", skill.meta.tokens)),
            status: TaskStatus::Done,
            ..Default::default()
        });
    }
    ctx.changed(Domain::Skills);
    Ok(Expanded { text: blocks.join("\n\n"), skills: names, notes })
}
