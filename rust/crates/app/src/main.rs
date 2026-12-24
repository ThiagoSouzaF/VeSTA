#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! O executável: abre os dados, monta os serviços e entrega a janela à interface.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result};
use tokio::runtime::Runtime;
use vesta_contract::{Event, attachments::PruneAttachments, chat::Chats, settings::GetSettings};
use vesta_hub::Hub;
use vesta_proc::Single;
use vesta_store::Store;
use windows::{
    Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
    core::{HSTRING, w},
};

/// Outra pasta de dados, para testes e desenvolvimento.
const DATA_DIR: &str = "VESTA_DATA_DIR";
/// Outra pasta de recursos, para rodar sem instalar.
const RESOURCES: &str = "VESTA_RESOURCES";
const OFFSCREEN: &str = "VESTA_OFFSCREEN";

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        // O agendador do Windows roda os agents por aqui, com o VeSTA fechado.
        Some("--vesta-agent") => std::process::exit(vesta_runner::main(args.collect())),
        Some("--vesta-judge") => std::process::exit(judge()?),
        _ => window().inspect_err(show),
    }
}

/// Sem console, um erro ao abrir só aparece numa caixa.
fn show(error: &anyhow::Error) {
    if std::env::var_os(OFFSCREEN).is_some() {
        return;
    }
    let text = HSTRING::from(format!("O VeSTA não conseguiu abrir.\n\n{error:#}"));
    // SAFETY: os textos vivem até a pessoa fechar a caixa.
    unsafe { MessageBoxW(None, &text, w!("VeSTA"), MB_OK | MB_ICONERROR) };
}

fn runtime() -> Result<Runtime> {
    let mut builder = tokio::runtime::Builder::new_multi_thread();
    builder.worker_threads(2).enable_all().build().context("Não deu para iniciar os serviços")
}

/// O juiz de um sistema: uma IA e nada mais, sem abrir os dados.
fn judge() -> Result<i32> {
    let runtime = runtime()?;
    let hub = Hub::new(runtime.handle().clone());
    vesta_chat::mount_oneshot(&hub, std::env::temp_dir(), Arc::new(vesta_ai::start));
    let code = runtime.block_on(vesta_skills::judge_cli(&hub));
    runtime.block_on(hub.stop());
    Ok(code)
}

fn window() -> Result<()> {
    let data = data_dir()?;
    let Some(single) = Single::claim(&data)? else { return Ok(()) };
    let runtime = runtime()?;
    let hub = Hub::new(runtime.handle().clone());
    let caller = hub.clone();
    single.on_call(move || caller.emit(Event::Called));
    let (notice, settings) = runtime.block_on(async {
        let notice = mount(&hub, &data)?;
        anyhow::Ok((notice, hub.ask(GetSettings).await?))
    })?;

    let offscreen = std::env::var_os(OFFSCREEN).is_some();
    vesta_ui::run(vesta_ui::Options { hub: hub.clone(), settings, notice, offscreen });

    runtime.block_on(hub.stop());
    Ok(())
}

/// Monta os serviços. Devolve o que a pessoa precisa saber ao abrir.
fn mount(hub: &Hub, data: &Path) -> Result<Option<String>> {
    vesta_backup::apply_pending(data)?;
    let store = Store::open(&data.join("vesta.db"))?;
    let notice = import(&store, data)?;
    vesta_desk::mount(hub, &store)?;
    vesta_ai::mount(hub);
    let resources = resources()?;
    vesta_files::mount(hub, data, &resources);
    vesta_memory::mount(hub, &store, data, resources.join("ai-memory.exe"));
    vesta_skills::mount(hub, &store, data, &resources);
    vesta_backup::mount(hub, &store, data);
    vesta_chat::mount(hub, &store, data.to_owned(), Arc::new(vesta_ai::start))?;
    // Depois das conversas: ao fechar, param de ouvir antes de os turnos serem interrompidos.
    vesta_quests::mount(hub, &store)?;
    vesta_agents::mount(hub, &store, data)?;
    vesta_teams::mount(hub, &store, data)?;
    vesta_places::mount(hub, &store, data)?;
    vesta_refine::mount(hub, &store, data)?;
    vesta_tools::mount(hub);
    vesta_voice::mount(hub, data);
    vesta_updates::mount(hub, env!("CARGO_PKG_VERSION"));
    vesta_remote::mount(hub, &store, resources.join("mobile"))?;
    tidy(hub);
    Ok(notice)
}

/// Traz os dados do VeSTA antigo. O que não deu para ler fica anotado num arquivo.
fn import(store: &Store, data: &Path) -> Result<Option<String>> {
    let done = vesta_store::import(store, &data.join("vesta.json"))?.unwrap_or_default();
    if done.skipped.is_empty() {
        return Ok(None);
    }
    let list = data.join("importacao.txt");
    std::fs::write(&list, done.skipped.join("\r\n"))?;
    let count = done.skipped.len();
    Ok(Some(format!(
        "Itens do VeSTA antigo que não puderam ser lidos: {count}. A lista está em {}.",
        list.display()
    )))
}

/// Os anexos de conversas que não existem mais saem do disco, sem atrasar a abertura.
fn tidy(hub: &Hub) {
    let work = hub.clone();
    hub.spawn(async move {
        let chats = work.ask(Chats).await?.into_iter().map(|c| c.id).collect();
        work.ask(PruneAttachments(chats)).await
    });
}

/// O que vem com o VeSTA: a memória e as skills de fábrica. Fica ao lado do executável.
fn resources() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os(RESOURCES) {
        return Ok(dir.into());
    }
    let exe = std::env::current_exe()?;
    Ok(exe.parent().context("O executável não tem pasta")?.join("resources"))
}

fn data_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os(DATA_DIR) {
        return Ok(dir.into());
    }
    let roaming = std::env::var_os("APPDATA").context("O Windows não informou a pasta de dados")?;
    Ok(PathBuf::from(roaming).join("VeSTA"))
}
