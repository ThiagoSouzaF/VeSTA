//! `vesta-judge`: o juiz dos sistemas que o VeSTA traz. O programa do sistema o chama com a tarefa em `X100_*`; ele
//! faz uma cópia descartável do projeto, pergunta à IA escolhida para o chat (`VESTA_JUDGE`) e traz de volta só a
//! pasta dos achados. O app chama [`judge_cli`] quando é aberto com `--vesta-judge`.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use vesta_contract::ai::{AskAi, Mode, Provider};
use vesta_hub::Hub;

use crate::disk;

const MINUTES: u64 = 90;

#[derive(Deserialize)]
struct Ai {
    provider: Provider,
    #[serde(default)]
    model: String,
}

pub struct Job {
    pub root: PathBuf,
    pub findings: PathBuf,
    pub task: String,
}

fn prompt(job: &Job, copy_dir: &Path) -> String {
    let copy = copy_dir.to_string_lossy();
    [
        "VeSTA, the desktop app that started you, put you in a disposable copy of the project with full access: run it, install, start it, open it in a browser, break things if that is how to judge. Nothing you change there reaches the owner, except the findings and screenshots the task below names. Never fix the work: judge it.".to_owned(),
        format!("The project folder of the task is this copy: {copy}"),
        String::new(),
        job.task.replace(&*job.root.to_string_lossy(), &copy),
    ]
    .join("\n")
}

/// Só os achados voltam: a pasta deles, ou só o arquivo quando ele fica na raiz.
fn bring_back(from: &Path, findings: &Path, relative: &Path) -> Result<()> {
    let (Some(folder), Some(target)) = (relative.parent(), findings.parent()) else { return Ok(()) };
    let files = if folder.as_os_str().is_empty() {
        vec![relative.to_string_lossy().into_owned()]
    } else {
        disk::walk(&from.join(folder))
    };
    for file in files {
        let source = from.join(folder).join(&file);
        if source.is_file() {
            disk::write(&target.join(&file), &fs::read(&source)?)?;
        }
    }
    Ok(())
}

async fn judge(hub: &Hub, temp: &Path, ai: (Provider, String), job: Job) -> Result<String> {
    let inside = |p: &Path| p.components().all(|c| !matches!(c, std::path::Component::ParentDir));
    let relative = job.findings.strip_prefix(&job.root).ok().filter(|p| inside(p));
    let relative = relative.context("Os achados precisam ficar dentro do projeto.")?.to_owned();
    if relative.as_os_str().is_empty() {
        bail!("Falta o arquivo dos achados.");
    }
    let (root, temp) = (job.root.clone(), temp.to_owned());
    let copy = tokio::task::spawn_blocking(move || vesta_copy::make(&root, &temp)).await??;
    let request = AskAi {
        provider: ai.0,
        model: ai.1,
        prompt: prompt(&job, &copy.dir),
        cwd: Some(copy.dir.to_string_lossy().into_owned()),
        mode: Mode::Edit,
        minutes: MINUTES,
    };
    let reply = hub.ask(request).await;
    bring_back(&copy.dir, &job.findings, &relative)?;
    let wrote = fs::metadata(&job.findings).is_ok_and(|m| m.len() > 0);
    match reply {
        // Um juiz que só respondeu: a resposta são os achados.
        Ok(text) => {
            if !wrote && !text.is_empty() {
                disk::write(&job.findings, text.as_bytes())?;
            }
            Ok(text)
        }
        Err(e) if wrote => Ok(e.to_string()),
        Err(e) => Err(e),
    }
}

/// Devolve o código de saída. Precisa de um hub com o serviço que atende [`AskAi`].
pub async fn judge_cli(hub: &Hub) -> i32 {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let (root, findings, task) = (var("X100_ROOT"), var("X100_FINDINGS"), var("X100_TASK"));
    if root.is_empty() || findings.is_empty() || task.is_empty() {
        println!(
            "vesta-judge: faltam X100_ROOT, X100_FINDINGS e X100_TASK (o programa do sistema os define)."
        );
        return 2;
    }
    let Ok(ai) = serde_json::from_str::<Ai>(&var("VESTA_JUDGE")) else {
        println!("vesta-judge: nenhuma IA de juiz. Use o sistema a partir de um chat do VeSTA.");
        return 2;
    };
    let job = Job { root: root.into(), findings: findings.into(), task };
    match judge(hub, &std::env::temp_dir(), (ai.provider, ai.model), job).await {
        Ok(text) => {
            println!("{text}");
            0
        }
        Err(e) => {
            println!("{e:#}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_task_points_at_the_copy_and_only_the_findings_come_back() {
        let (project, temp) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let root = project.path().to_owned();
        let findings = root.join(".100x").join("review").join("findings.md");
        let hub = Hub::new(tokio::runtime::Handle::current());
        let original = root.to_string_lossy().into_owned();
        hub.serve(move |ask: AskAi| {
            let original = original.clone();
            async move {
                let copy = PathBuf::from(ask.cwd.context("sem pasta")?);
                assert!(!ask.prompt.contains(&original), "todo caminho aponta para a cópia");
                disk::write(&copy.join(".100x/review/findings.md"), b"Ready to ship: yes")?;
                disk::write(&copy.join(".100x/review/tela.png"), b"png")?;
                disk::write(&copy.join("app.js"), b"mexido pelo juiz")?;
                Ok("ok".to_owned())
            }
        });
        let task = format!("Read {}. Write to {}.", root.join("brief.md").display(), findings.display());
        let job = Job { root: root.clone(), findings: findings.clone(), task };
        let reply = judge(&hub, temp.path(), (Provider::Codex, String::new()), job).await.unwrap();
        assert_eq!(reply, "ok");
        assert_eq!(fs::read_to_string(&findings).unwrap(), "Ready to ship: yes");
        assert!(findings.with_file_name("tela.png").is_file());
        assert!(!root.join("app.js").exists(), "nada mais volta");
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0, "a cópia some");

        let outside = Job { root: root.clone(), findings: temp.path().join("x.md"), task: "t".into() };
        assert!(judge(&hub, temp.path(), (Provider::Codex, String::new()), outside).await.is_err());
    }
}
