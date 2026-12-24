//! O que vai para um lugar: o agent, as lições mantidas, as skills dele e o horário.

use anyhow::Result;
use vesta_contract::{
    agents::{Agent, SkillText},
    places::HERE,
    project::Projects,
    skills::ReadSkill,
};
use vesta_runner::Package;

use crate::Ctx;

/// O `SKILL.md` sem o cabeçalho.
fn body_of(text: &str) -> &str {
    let text = text.trim_start_matches('\u{feff}');
    let body = text.strip_prefix("---").and_then(|rest| rest.split_once("\n---")).map(|(_, body)| body);
    body.unwrap_or(text).trim()
}

/// Numa VPS não existe a pasta do projeto deste PC: o agent trabalha na `work/` dele.
pub async fn of(ctx: &Ctx, agent: &Agent, place: &str) -> Result<Package> {
    let project = match &agent.project_id {
        Some(id) => ctx.hub.ask(Projects).await?.into_iter().find(|p| p.id == *id),
        None => None,
    };
    let mut skills = Vec::new();
    for name in &agent.skill_names {
        // Uma apagada ou desligada na biblioteca fica de fora.
        if let Ok(skill) = ctx.hub.ask(ReadSkill(name.clone())).await
            && skill.meta.enabled
        {
            skills.push(SkillText { name: name.clone(), body: body_of(&skill.text).into() });
        }
    }
    let cwd = project.as_ref().filter(|_| place == HERE).map(|p| p.path.clone());
    let name = project.map(|p| p.name).unwrap_or_default();
    Ok(Package::new(agent, cwd, name, skills))
}
