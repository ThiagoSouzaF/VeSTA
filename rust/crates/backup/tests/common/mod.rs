//! Uma "instalação" do VeSTA em pasta temporária, com o serviço montado em um hub.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use tempfile::TempDir;
use vesta_backup::{DriveUrls, OpenBrowser, Options, mount_with};
use vesta_hub::Hub;
use vesta_store::Store;

#[allow(dead_code)] // cada arquivo de teste usa uma parte
pub struct App {
    pub hub: Hub,
    pub store: Store,
    pub data: TempDir,
}

#[allow(dead_code)]
impl App {
    pub fn folder(&self) -> PathBuf {
        self.data.path().join("backups")
    }

    pub fn write(&self, name: &str, text: &str) {
        write(self.data.path(), name, text);
    }

    pub fn read(&self, name: &str) -> String {
        fs::read_to_string(self.data.path().join(name)).unwrap_or_default()
    }
}

pub fn write(root: &Path, name: &str, text: &str) {
    let file = root.join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

#[allow(dead_code)]
pub fn app() -> App {
    app_with(DriveUrls::google(), Arc::new(|_| anyhow::bail!("sem navegador nos testes")))
}

pub fn app_with(drive_urls: DriveUrls, open_browser: OpenBrowser) -> App {
    // Na pasta do build: o hub mantém o banco aberto até o fim do processo, e o Windows não deixa apagar.
    let data = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let store = Store::open(&data.path().join("vesta.db")).unwrap();
    let hub = Hub::new(tokio::runtime::Handle::current());
    let options = Options {
        default_folder: data.path().join("backups"),
        drive_urls,
        open_browser,
        retry_delays: vec![Duration::from_millis(10); 3],
        automatic: false,
    };
    mount_with(&hub, &store, data.path(), options);
    App { hub, store, data }
}
