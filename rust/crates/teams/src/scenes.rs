//! O visual salvo de uma equipe: um cenário pronto (nada é copiado) ou uma cena própria, guardada em
//! `team-scenes/<id>.html`. Gerar e desenhar cenas fica para depois.

use std::{fs, path::PathBuf};

use anyhow::{Context, Result, bail};
use vesta_contract::{now, teams::*};

use crate::Ctx;

fn file(ctx: &Ctx, team: &str) -> Result<PathBuf> {
    let safe = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if team.is_empty() || team.len() > 60 || !team.chars().all(safe) {
        bail!("Id de equipe inválido");
    }
    Ok(ctx.scenes.join(format!("{team}.html")))
}

pub fn remove(ctx: &Ctx, team: &str) -> Result<()> {
    let path = file(ctx, team)?;
    if path.exists() {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub fn preset(ctx: &Ctx, SetScenePreset { team, preset }: SetScenePreset) -> Result<Team> {
    let found = scene_preset(&preset).context("Esse estilo não existe")?;
    let saved = ctx.change(&team, |t| {
        t.visual = Some(TeamVisual {
            preset: Some(found.id.into()),
            name: found.name.into(),
            created_at: now(),
            ..Default::default()
        });
        Ok(())
    })?;
    remove(ctx, &team)?;
    Ok(saved)
}

pub fn save(ctx: &Ctx, scene: SaveTeamScene) -> Result<Team> {
    let problems = scene_problems(&scene.html);
    if !problems.is_empty() {
        bail!("Essa cena não passou na verificação: {}", problems.join("; "));
    }
    let path = file(ctx, &scene.team)?;
    let clip = |text: &str, max| text.trim().chars().take(max).collect::<String>();
    ctx.change(&scene.team, |t| {
        // O arquivo existe antes de a equipe apontar para ele, e nunca fica pela metade.
        fs::create_dir_all(&ctx.scenes)?;
        let part = path.with_extension("part");
        fs::write(&part, &scene.html)?;
        fs::rename(&part, &path)?;
        let rev = t.visual.as_ref().and_then(|v| v.rev).unwrap_or(0) + 1;
        let name = clip(&scene.name, 40);
        t.visual = Some(TeamVisual {
            name: if name.is_empty() { "Cena".into() } else { name },
            prompt: clip(&scene.prompt, 500),
            provider: clip(&scene.provider, 20),
            model: clip(&scene.model, 80),
            created_at: now(),
            rev: Some(rev),
            ..Default::default()
        });
        Ok(())
    })
}

pub fn toggle(ctx: &Ctx, ToggleTeamVisual { team, enabled }: ToggleTeamVisual) -> Result<Team> {
    ctx.change(&team, |t| {
        t.visual.as_mut().context("Esta equipe ainda não tem um visual")?.enabled = enabled;
        Ok(())
    })
}

pub fn clear(ctx: &Ctx, team: &str) -> Result<Team> {
    let saved = ctx.change(team, |t| {
        t.visual = None;
        Ok(())
    })?;
    remove(ctx, team)?;
    Ok(saved)
}

/// Conferida de novo na leitura: o arquivo pode ter vindo de um backup ou mudado por fora.
pub fn read(ctx: &Ctx, team: &str) -> Result<Option<String>> {
    let own = ctx.load(team)?.visual.is_some_and(|v| v.preset.is_none() && v.kind == "scene");
    let path = file(ctx, team)?;
    if !own || !path.exists() {
        return Ok(None);
    }
    let html = fs::read_to_string(path)?;
    Ok(Some(html).filter(|html| scene_problems(html).is_empty()))
}
