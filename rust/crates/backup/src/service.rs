//! O que cada pedido faz. Um backup ou restauração de cada vez.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use anyhow::{Result, anyhow};
use serde_json::json;
use vesta_contract::{
    Event,
    backup::*,
    chat::{Running, StopChat},
    event::Domain,
    now,
};
use vesta_hub::Hub;
use vesta_store::Store;

use crate::{Options, archive, config, crypto, drive::Drive, files, folder, restore, secrets};

pub struct Service {
    hub: Hub,
    store: Store,
    data_dir: PathBuf,
    default_folder: PathBuf,
    pub drive: Drive,
    busy: tokio::sync::Mutex<()>,
    running: AtomicBool,
    finished: AtomicU64,
}

impl Service {
    pub fn new(hub: &Hub, store: &Store, data_dir: &Path, options: Options) -> Self {
        Self {
            hub: hub.clone(),
            store: store.clone(),
            data_dir: data_dir.into(),
            drive: Drive::new(data_dir, &options),
            default_folder: options.default_folder,
            busy: Default::default(),
            running: AtomicBool::new(false),
            finished: AtomicU64::new(0),
        }
    }

    fn changed(&self) {
        self.hub.emit(Event::Changed(Domain::Backup));
    }

    fn password_file(&self) -> PathBuf {
        self.data_dir.join("backup-senha.dpapi")
    }

    fn folder(&self, config: &BackupConfig) -> PathBuf {
        if config.folder.is_empty() { self.default_folder.clone() } else { PathBuf::from(&config.folder) }
    }

    pub fn state(&self) -> Result<BackupState> {
        let (config, last) = config::load(&self.store)?;
        Ok(BackupState {
            folder: self.folder(&config),
            default_folder: self.default_folder.clone(),
            running: self.running.load(Ordering::SeqCst),
            protected: self.password_file().exists(),
            drive: self.drive.status(),
            config,
            last,
        })
    }

    fn state_after_change(&self) -> Result<BackupState> {
        self.changed();
        self.state()
    }

    pub fn save_config(&self, config: BackupConfig) -> Result<BackupState> {
        config::save(&self.store, config)?;
        self.state_after_change()
    }

    pub fn set_password(&self, password: &str) -> Result<BackupState> {
        if password.is_empty() {
            secrets::remove(&self.password_file())?;
        } else {
            crypto::check_password(password)?;
            secrets::write(&self.password_file(), password)?;
        }
        self.state_after_change()
    }

    pub async fn list(&self) -> Result<Vec<BackupFile>> {
        let dir = self.folder(&config::load(&self.store)?.0);
        tokio::task::spawn_blocking(move || folder::list(&dir)).await?
    }

    /// Grava o .zip na pasta. Quem chama segura `busy`.
    async fn write_backup(&self, folder: PathBuf) -> Result<PathBuf> {
        let (store, data_dir, password_file) =
            (self.store.clone(), self.data_dir.clone(), self.password_file());
        tokio::task::spawn_blocking(move || {
            let password = secrets::read(&password_file)?;
            archive::create(&store, &data_dir, &folder, password.as_deref(), now())
        })
        .await?
    }

    /// O .zip da pasta é o backup; a cópia no Drive é um extra, e a falha dela nunca desfaz o backup.
    async fn backup(&self) -> Result<()> {
        let (config, _) = config::load(&self.store)?;
        let folder = self.folder(&config);
        let file = self.write_backup(folder.clone()).await?;
        folder::prune(&folder, config.keep)?;
        config::patch(
            &self.store,
            &json!({
                "lastAt": now(), "lastFile": file, "lastSize": std::fs::metadata(&file)?.len(),
                "lastWarning": "", "lastError": "",
            }),
        )?;
        self.changed();
        if config.drive && self.drive.status().connected {
            // A falha fica registrada no estado.
            if self.upload(&file).await.is_ok() {
                // A limpeza do Drive fica para a próxima rodada se falhar.
                let _ = self.drive.prune(config.keep).await;
            }
        }
        Ok(())
    }

    /// Envia ao Drive e registra como foi.
    pub async fn upload(&self, file: &Path) -> Result<DriveBackup> {
        let sent = self.drive.upload(file).await;
        let patch = match &sent {
            Ok(sent) => json!({ "driveAt": now(), "driveFile": sent.name, "driveError": "" }),
            Err(e) => json!({ "driveError": format!("{e:#}"), "driveErrorAt": now() }),
        };
        config::patch(&self.store, &patch)?;
        self.changed();
        sent
    }

    /// Um segundo pedido durante um backup recebe o resultado daquele, sem fazer outro.
    pub async fn backup_now(&self) -> Result<BackupState> {
        let seen = self.finished.load(Ordering::SeqCst);
        let _busy = self.busy.lock().await;
        if self.finished.load(Ordering::SeqCst) != seen {
            let last = config::load(&self.store)?.1;
            return if last.last_error.is_empty() { self.state() } else { Err(anyhow!(last.last_error)) };
        }
        self.running.store(true, Ordering::SeqCst);
        self.changed();
        let done = self.backup().await;
        self.running.store(false, Ordering::SeqCst);
        self.finished.fetch_add(1, Ordering::SeqCst);
        if let Err(e) = &done {
            config::patch(&self.store, &json!({ "lastError": format!("{e:#}"), "lastErrorAt": now() }))?;
        }
        self.changed();
        done.and_then(|()| self.state())
    }

    pub async fn run_if_due(&self) {
        if let Ok((config, last)) = config::load(&self.store)
            && config::due(config.auto, last.last_at, now())
        {
            // A falha fica registrada para a tela mostrar.
            let _ = self.backup_now().await;
        }
    }

    /// A senha informada ou a guardada aqui; `Ok(Err(..))` quando é preciso perguntar.
    async fn opened(
        self: &Arc<Self>,
        file: PathBuf,
        password: Option<String>,
    ) -> Result<std::result::Result<restore::Opened, bool>> {
        let service = self.clone();
        tokio::task::spawn_blocking(move || {
            let given = password.filter(|p| !p.is_empty());
            let wrong = given.is_some();
            let password = match given {
                Some(password) => Some(password),
                None => secrets::read(&service.password_file()).unwrap_or_default(),
            };
            match restore::open(&file, &service.data_dir, password.as_deref()) {
                Err(e) if e.downcast_ref::<crypto::PasswordError>().is_some() => Ok(Err(wrong)),
                other => other.map(Ok),
            }
        })
        .await?
    }

    pub async fn inspect(self: &Arc<Self>, file: PathBuf, password: Option<String>) -> Result<Inspection> {
        Ok(match self.opened(file, password).await? {
            Ok(backup) => Inspection::Ready(backup.manifest),
            Err(wrong) => Inspection::NeedsPassword { wrong },
        })
    }

    pub async fn restore(self: &Arc<Self>, file: PathBuf, password: Option<String>) -> Result<Restore> {
        let _busy = self.busy.lock().await;
        let mut backup = match self.opened(file.clone(), password).await? {
            Ok(backup) => backup,
            Err(wrong) => return Ok(Restore::NeedsPassword { wrong }),
        };
        // Sem serviço de chat não há respostas a parar.
        for chat in self.hub.ask(Running).await.unwrap_or_default() {
            let _ = self.hub.ask(StopChat(chat)).await;
        }
        let data_dir = self.data_dir.clone();
        let (backup, warnings) = tokio::task::spawn_blocking(move || {
            let warnings = restore::stage(&mut backup, &data_dir);
            (backup, warnings)
        })
        .await?;
        let pending = self.data_dir.join(restore::PENDING);
        let finish = async {
            let warnings = warnings?;
            // A cópia do que há hoje, sem rodízio: ela não pode apagar o backup que está sendo restaurado.
            self.write_backup(self.folder(&config::load(&self.store)?.0)).await?;
            restore::commit(&self.data_dir, &file, &backup.manifest)?;
            Ok::<_, anyhow::Error>(warnings)
        };
        match finish.await {
            Ok(warnings) => {
                // Um backup baixado do Drive já cumpriu o papel dele.
                if file.starts_with(self.data_dir.join("downloads")) {
                    let _ = std::fs::remove_file(&file);
                }
                self.changed();
                Ok(Restore::Staged { manifest: backup.manifest, warnings })
            }
            Err(e) => {
                files::remove_dir(&pending)?;
                Err(e)
            }
        }
    }

    pub fn set_drive_client(&self, client: SetDriveClient) -> Result<BackupState> {
        self.drive.set_client(client)?;
        self.state_after_change()
    }

    pub async fn connect_drive(&self) -> Result<BackupState> {
        let connected = self.drive.connect(|| self.changed()).await;
        self.changed();
        connected.and_then(|()| self.state())
    }

    pub async fn disconnect_drive(&self) -> Result<BackupState> {
        self.drive.disconnect().await?;
        self.state_after_change()
    }

    pub async fn download(&self, id: &str) -> Result<PathBuf> {
        self.drive.download(id, &self.data_dir.join("downloads")).await
    }
}
