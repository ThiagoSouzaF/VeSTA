//! Git das equipes: uma cópia de trabalho (e uma branch) por agent que edita, para um não pisar no arquivo do outro, e
//! a junção que a pessoa aprova. Só roda na pasta do projeto ou nas cópias que o VeSTA criou.

use std::{ffi::OsStr, path::Path, time::Duration};

use anyhow::{Context, Result, bail};
use vesta_contract::teams::Merged;

const TIMEOUT: Duration = Duration::from_secs(60);

async fn git(dir: &Path, args: &[&(dyn AsRef<OsStr> + Sync)]) -> Result<String> {
    let mut command = vesta_proc::command("git");
    command.arg("-C").arg(dir).args(args.iter().map(|a| a.as_ref())).kill_on_drop(true);
    let output = tokio::time::timeout(TIMEOUT, command.output())
        .await
        .context("O git demorou demais")?
        .context("Não deu para rodar o git")?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

pub async fn is_repo(dir: &Path) -> bool {
    git(dir, &[&"rev-parse", &"--is-inside-work-tree"]).await.is_ok_and(|out| out == "true")
}

/// A pasta do agent: a que já existe, ou uma nova a partir do commit atual do projeto.
pub async fn ensure_worktree(project: &Path, dir: &Path, branch: &str) -> Result<()> {
    if dir.join(".git").exists() {
        return Ok(());
    }
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let head = format!("refs/heads/{branch}");
    if git(project, &[&"rev-parse", &"--verify", &"--quiet", &head]).await.is_ok() {
        git(project, &[&"worktree", &"add", &dir, &branch]).await?;
    } else {
        git(project, &[&"worktree", &"add", &"-b", &branch, &dir]).await?;
    }
    Ok(())
}

pub async fn remove_worktree(project: &Path, dir: &Path) -> Result<()> {
    // Se o git já não a conhece, ainda resta apagar a pasta.
    let _ = git(project, &[&"worktree", &"remove", &"--force", &dir]).await;
    if dir.exists() {
        std::fs::remove_dir_all(dir)?;
    }
    git(project, &[&"worktree", &"prune"]).await?;
    Ok(())
}

/// Como [`remove_worktree`], mas falha em vez de apagar o que não tem commit.
pub async fn retire_worktree(project: &Path, dir: &Path) -> Result<()> {
    if dir.exists() {
        git(project, &[&"worktree", &"remove", &dir]).await?;
    }
    Ok(())
}

async fn clean(dir: &Path) -> Result<bool> {
    Ok(git(dir, &[&"status", &"--porcelain"]).await?.is_empty())
}

/// Junta a branch do agent na branch em que o projeto está. Só sem nada pendente dos dois lados; um conflito é desfeito
/// e avisado, nunca deixado pela metade.
pub async fn merge(project: &Path, worktree: &Path, branch: &str) -> Result<Merged> {
    if !clean(project).await? {
        bail!("O projeto tem mudanças sem commit. Salve ou guarde essas mudanças antes de juntar.");
    }
    if worktree.exists() && !clean(worktree).await? {
        bail!("A pasta do agent tem mudanças sem commit. Peça para ele fazer o commit antes de juntar.");
    }
    let into = git(project, &[&"rev-parse", &"--abbrev-ref", &"HEAD"]).await?;
    match git(project, &[&"merge", &"--no-ff", &"--no-edit", &branch]).await {
        Ok(out) => {
            let skip = out.chars().count().saturating_sub(400);
            Ok(Merged { into, output: out.chars().skip(skip).collect() })
        }
        Err(_) => {
            let _ = git(project, &[&"merge", &"--abort"]).await;
            bail!("Não deu para juntar {branch} em {into} sem conflito. Nada mudou no projeto.")
        }
    }
}

/// Commits da branch que a do projeto ainda não tem.
pub async fn ahead(project: &Path, branch: &str) -> u32 {
    let range = format!("HEAD..{branch}");
    let count = git(project, &[&"rev-list", &"--count", &range]).await;
    count.ok().and_then(|n| n.parse().ok()).unwrap_or(0)
}
