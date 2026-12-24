//! A pasta de cada agent antes de a equipe começar.

use std::path::Path;

use anyhow::Result;
use vesta_contract::{ai::Mode, project::Project, teams::*};

use crate::{Ctx, git, note, short};

/// Quem edita ganha a própria cópia de trabalho (branch `equipe/<equipe>/<agent>`) se o projeto usa git; senão todos
/// dividem a pasta do projeto.
pub async fn prepare(ctx: &Ctx, team: &Team, project: &Project) -> Result<()> {
    let editors: Vec<&Member> =
        team.members.iter().filter(|m| m.mode != Mode::Read && !m.is_remote()).collect();
    if editors.is_empty() {
        return Ok(());
    }
    let repo = Path::new(&project.path);
    if !git::is_repo(repo).await {
        if !team.shared_noted {
            ctx.change(&team.id, |t| {
                note(t, None, "O projeto não usa git: os agents dividem a mesma pasta.");
                t.shared_noted = true;
                Ok(())
            })?;
        }
        return Ok(());
    }
    for m in editors {
        if m.branch.is_some() && m.workdir.as_deref().is_some_and(|dir| Path::new(dir).is_dir()) {
            continue;
        }
        let dir = ctx.worktrees.join(&team.id).join(&m.id);
        let branch = format!("equipe/{}/{}", slug(&team.name), m.id);
        let made = git::ensure_worktree(repo, &dir, &branch).await;
        ctx.change(&team.id, |t| {
            match made {
                Ok(()) => {
                    if let Some(member) = t.member_mut(&m.id) {
                        member.workdir = Some(dir.to_string_lossy().into_owned());
                        member.branch = Some(branch);
                    }
                }
                Err(e) => note(
                    t,
                    None,
                    &format!(
                        "{} vai trabalhar na pasta do projeto: não deu para criar a pasta dele ({}).",
                        m.name,
                        short(&format!("{e:#}"))
                    ),
                ),
            }
            Ok(())
        })?;
    }
    Ok(())
}
