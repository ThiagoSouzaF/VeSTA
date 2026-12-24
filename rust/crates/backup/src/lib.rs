//! O serviço de backup: um .zip legível em qualquer lugar e que restaura o app, o agendamento, a proteção por senha e
//! a cópia no Google Drive do próprio usuário.

mod apply;
mod archive;
mod config;
mod crypto;
mod drive;
mod drive_auth;
mod drive_files;
mod files;
mod folder;
mod readable;
mod restore;
mod secrets;
mod service;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use vesta_contract::backup::*;
use vesta_hub::Hub;
use vesta_store::Store;

pub use apply::apply_pending;
pub use drive::{DriveUrls, OpenBrowser};

use crate::service::Service;

const FIRST_CHECK: Duration = Duration::from_secs(3 * 60);
const CHECK_EVERY: Duration = Duration::from_secs(30 * 60);

/// O que os testes trocam: nada de Documentos, Google nem navegador de verdade.
#[doc(hidden)]
pub struct Options {
    pub default_folder: PathBuf,
    pub drive_urls: DriveUrls,
    pub open_browser: OpenBrowser,
    pub retry_delays: Vec<Duration>,
    pub automatic: bool,
}

impl Options {
    pub fn of(data_dir: &Path) -> Self {
        // Uma pasta de dados de teste guarda os backups dentro dela e não faz backup sozinha.
        let testing = std::env::var_os("VESTA_DATA_DIR").is_some();
        let documents = (!testing).then(dirs::document_dir).flatten();
        Self {
            default_folder: documents.map_or_else(|| data_dir.join("backups"), |d| d.join("VeSTA-backups")),
            drive_urls: DriveUrls::google(),
            open_browser: Arc::new(drive_auth::open_in_browser),
            retry_delays: vec![Duration::from_secs(1), Duration::from_secs(4)],
            automatic: !testing,
        }
    }
}

pub fn mount(hub: &Hub, store: &Store, data_dir: &Path) {
    mount_with(hub, store, data_dir, Options::of(data_dir));
}

#[doc(hidden)]
pub fn mount_with(hub: &Hub, store: &Store, data_dir: &Path, options: Options) {
    let automatic = options.automatic;
    let service = Arc::new(Service::new(hub, store, data_dir, options));
    macro_rules! serve {
        ($request:pat $(, type $ty:ty)? => $body:expr, $s:ident) => {{
            let service = service.clone();
            hub.serve(move |$request$(: $ty)?| {
                let $s = service.clone();
                async move { $body }
            });
        }};
    }
    serve!(GetBackupState => s.state(), s);
    serve!(SaveBackupConfig(config) => s.save_config(config), s);
    serve!(BackupNow => s.backup_now().await, s);
    serve!(ListBackups => s.list().await, s);
    serve!(InspectBackup { file, password } => s.inspect(file, password).await, s);
    serve!(RestoreBackup { file, password } => s.restore(file, password).await, s);
    serve!(SetBackupPassword(password) => s.set_password(&password), s);
    serve!(client, type SetDriveClient => s.set_drive_client(client), s);
    serve!(ConnectDrive => s.connect_drive().await, s);
    serve!(DisconnectDrive => s.disconnect_drive().await, s);
    serve!(DriveBackups => s.drive.list().await, s);
    serve!(UploadBackup(file) => s.upload(&file).await, s);
    serve!(DownloadBackup(id) => s.download(&id).await, s);

    if automatic {
        let task = hub.spawn(async move {
            tokio::time::sleep(FIRST_CHECK).await;
            loop {
                service.run_if_due().await;
                tokio::time::sleep(CHECK_EVERY).await;
            }
        });
        hub.on_stop(move || async move { task.abort() });
    }
}
