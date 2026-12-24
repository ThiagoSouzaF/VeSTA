//! Os arquivos da pasta de um chat e os anexos das conversas.

mod attachments;
mod diagram;
mod open;
mod paths;
mod text;
mod tree;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result, anyhow};
use vesta_contract::{
    Event,
    attachments::{
        AttachmentFolder, CommitAttachments, DiscardAttachment, OpenAttachment, PruneAttachments,
        RemoveAttachments, StageBytes, StagePaths,
    },
    chat::GetChat,
    files::{ListDir, Listing, ReadText, SearchFiles, ShowDiagrams, WriteText},
    project::Projects,
};
use vesta_hub::Hub;

use attachments::Vault;
use diagram::Diagrams;

/// `resources`: o que vem com o VeSTA.
pub fn mount(hub: &Hub, data_dir: &Path, resources: &Path) {
    let diagrams = Diagrams { library: resources.join("mermaid.min.js"), dir: data_dir.join("diagrams") };
    hub.serve(move |ShowDiagrams(sources)| {
        let diagrams = diagrams.clone();
        blocking(move || diagrams.show(&sources))
    });
    serve_files(hub);
    serve_attachments(hub, Vault::new(data_dir.join("attachments")));
}

/// Roda o trabalho de disco fora das threads do runtime.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(work).await.context("O trabalho no disco falhou")?
}

/// A pasta da conversa, sempre decidida aqui e nunca pela tela: a de trabalho dela, a do projeto, ou nenhuma.
async fn root_of(hub: &Hub, chat: String) -> Result<Option<PathBuf>> {
    let head = hub.ask(GetChat(chat)).await?;
    if let Some(dir) = head.extra.get("workdir").and_then(|v| v.as_str())
        && Path::new(dir).is_dir()
    {
        return Ok(Some(dir.into()));
    }
    let Some(id) = head.project_id else { return Ok(None) };
    let project = hub.ask(Projects).await?.into_iter().find(|p| p.id == id);
    Ok(Some(project.context("O projeto deste chat não existe mais")?.path.into()))
}

async fn folder_of(hub: &Hub, chat: String) -> Result<PathBuf> {
    root_of(hub, chat).await?.ok_or_else(|| anyhow!("Esta conversa não tem uma pasta de projeto"))
}

fn serve_files(hub: &Hub) {
    let h = hub.clone();
    hub.serve(move |r: ListDir| {
        let h = h.clone();
        async move {
            match root_of(&h, r.chat).await? {
                Some(root) => blocking(move || tree::list(&root, &r.dir)).await,
                None => Ok(Listing { no_project: true, ..Listing::default() }),
            }
        }
    });
    let h = hub.clone();
    hub.serve(move |r: SearchFiles| {
        let h = h.clone();
        async move {
            let root = folder_of(&h, r.chat).await?;
            blocking(move || tree::search(&root, &r.query)).await
        }
    });
    let h = hub.clone();
    hub.serve(move |r: ReadText| {
        let h = h.clone();
        async move {
            let root = folder_of(&h, r.chat).await?;
            blocking(move || text::read(&root, &r.path)).await
        }
    });
    // Uma gravação por vez: duas com a mesma versão não podem passar juntas pela conferência.
    let writing = Arc::new(Mutex::new(()));
    let h = hub.clone();
    hub.serve(move |r: WriteText| {
        let (h, writing) = (h.clone(), writing.clone());
        async move {
            let root = folder_of(&h, r.chat).await?;
            blocking(move || {
                let _one = writing.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                text::write(&root, &r.path, &r.text, r.version.as_deref())
            })
            .await
        }
    });
}

/// Registra um pedido que é só trabalho de disco no cofre de anexos.
fn on_vault<R: vesta_contract::Request>(
    hub: &Hub,
    vault: &Vault,
    work: impl Fn(&Vault, R) -> Result<R::Reply> + Copy + Send + Sync + 'static,
) {
    let vault = vault.clone();
    hub.serve(move |request: R| {
        let vault = vault.clone();
        blocking(move || work(&vault, request))
    });
}

fn serve_attachments(hub: &Hub, vault: Vault) {
    on_vault(hub, &vault, |v, r: StagePaths| Ok(v.stage_paths(&r.0)));
    on_vault(hub, &vault, |v, r: StageBytes| v.stage_bytes(&r.name, &r.bytes));
    on_vault(hub, &vault, |v, r: DiscardAttachment| v.discard(&r.0));
    on_vault(hub, &vault, |v, r: CommitAttachments| v.commit(&r.chat, &r.ids));
    on_vault(hub, &vault, |v, r: AttachmentFolder| Ok(v.chat_dir(&r.0)?.to_string_lossy().into_owned()));
    on_vault(hub, &vault, |v, r: RemoveAttachments| v.remove_chat(&r.0));
    on_vault(hub, &vault, |v, r: PruneAttachments| v.prune(&r.0));
    on_vault(hub, &vault, |v, r: OpenAttachment| open::open(&v.file_of(&r.chat, &r.id)?));

    // Apagar um chat apaga os anexos dele; o que ficou sem envio há um dia sai na abertura.
    let mut events = hub.listen();
    hub.spawn(async move {
        let sweeper = vault.clone();
        // Falhar na limpeza não impede nada: ela é tentada de novo na próxima abertura.
        let _ = blocking(move || sweeper.sweep(std::time::SystemTime::now())).await;
        while let Some(event) = events.recv().await {
            if let Event::ChatRemoved { chat } = event {
                let vault = vault.clone();
                let _ = blocking(move || vault.remove_chat(&chat)).await;
            }
        }
    });
}

#[cfg(test)]
mod tests;
