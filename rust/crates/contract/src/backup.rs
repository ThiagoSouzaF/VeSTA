//! Backup: a configuração (a mesma do app Electron), o resultado das execuções e os pedidos. Os pedidos com senha ou
//! chave não derivam `Debug` de propósito, para nada disso ir parar em um log.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{Extra, request};

/// De quanto em quanto tempo o backup automático roda. Um valor desconhecido vale o padrão.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", from = "String")]
pub enum Auto {
    Off,
    #[default]
    Daily,
    Weekly,
}

impl From<String> for Auto {
    fn from(value: String) -> Self {
        match value.as_str() {
            "off" => Self::Off,
            "weekly" => Self::Weekly,
            _ => Self::Daily,
        }
    }
}

/// Quantos backups dá para guardar.
pub const KEEP: [usize; 5] = [3, 5, 10, 20, 30];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BackupConfig {
    /// Vazio: a pasta padrão (Documentos\VeSTA-backups).
    pub folder: String,
    pub auto: Auto,
    pub keep: usize,
    /// Enviar também ao Google Drive, quando conectado.
    pub drive: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for BackupConfig {
    fn default() -> Self {
        Self { folder: String::new(), auto: Auto::Daily, keep: 10, drive: true, extra: Extra::new() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LastRestore {
    pub at: i64,
    pub from: String,
    pub created_at: i64,
    /// O que não voltou.
    pub errors: Vec<String>,
}

/// Como foi a última execução. Horários em milissegundos; 0 é "nunca".
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LastRun {
    pub last_at: i64,
    pub last_file: String,
    pub last_size: u64,
    pub last_warning: String,
    pub last_error: String,
    pub last_error_at: i64,
    pub drive_at: i64,
    pub drive_file: String,
    pub drive_error: String,
    pub drive_error_at: i64,
    pub last_restore: Option<LastRestore>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DriveStatus {
    /// O cliente OAuth já foi informado.
    pub configured: bool,
    pub connected: bool,
    pub email: String,
    pub name: String,
    /// O nome da pasta no Drive.
    pub folder: String,
    pub connected_at: i64,
    pub error: String,
    pub signing_in: bool,
}

#[derive(Clone, Debug, Default)]
pub struct BackupState {
    pub config: BackupConfig,
    /// A pasta em uso (a escolhida ou a padrão).
    pub folder: PathBuf,
    pub default_folder: PathBuf,
    pub running: bool,
    pub last: LastRun,
    /// Os próximos backups saem protegidos por senha.
    pub protected: bool,
    pub drive: DriveStatus,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BackupFile {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub modified_at: i64,
    pub encrypted: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DriveBackup {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub created_at: i64,
    /// O computador que enviou.
    pub computer: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Counts {
    pub chats: usize,
    pub wiki_pages: usize,
    pub attachments: usize,
    pub skills: usize,
    pub systems: usize,
    pub team_scenes: usize,
}

/// O que o backup diz de si mesmo (`restaurar/manifesto.json`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Manifest {
    pub format: u32,
    pub created_at: i64,
    pub app_version: String,
    pub counts: Counts,
    pub memory: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inspection {
    Ready(Manifest),
    NeedsPassword { wrong: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Restore {
    /// Preparado: o app precisa reiniciar para trocar os dados.
    Staged {
        manifest: Manifest,
        warnings: Vec<String>,
    },
    NeedsPassword {
        wrong: bool,
    },
}

pub struct GetBackupState;
/// Grava pasta, agendamento, quantos guardar e o envio ao Drive.
pub struct SaveBackupConfig(pub BackupConfig);
pub struct BackupNow;
/// Os backups da pasta em uso, do mais recente para o mais antigo.
pub struct ListBackups;
/// Lê o manifesto, para a tela confirmar antes de restaurar. Sem senha, tenta a que está guardada aqui.
pub struct InspectBackup {
    pub file: PathBuf,
    pub password: Option<String>,
}
/// Para as respostas em andamento, guarda uma cópia do que há hoje e prepara a troca para o próximo início.
pub struct RestoreBackup {
    pub file: PathBuf,
    pub password: Option<String>,
}
/// Vazio tira a proteção.
pub struct SetBackupPassword(pub String);
/// O cliente OAuth "App para computador" do Google Cloud da própria pessoa.
pub enum SetDriveClient {
    /// O JSON que o Google oferece para baixar.
    Json(String),
    Keys {
        client_id: String,
        client_secret: String,
    },
}
/// Abre o navegador e espera o login.
pub struct ConnectDrive;
pub struct DisconnectDrive;
pub struct DriveBackups;
pub struct UploadBackup(pub PathBuf);
/// Baixa um backup do Drive e devolve o caminho, para inspecionar e restaurar.
pub struct DownloadBackup(pub String);

request! {
    GetBackupState => BackupState;
    SaveBackupConfig => BackupState;
    BackupNow => BackupState;
    ListBackups => Vec<BackupFile>;
    InspectBackup => Inspection;
    RestoreBackup => Restore;
    SetBackupPassword => BackupState;
    SetDriveClient => BackupState;
    ConnectDrive => BackupState;
    DisconnectDrive => BackupState;
    DriveBackups => Vec<DriveBackup>;
    UploadBackup => DriveBackup;
    DownloadBackup => PathBuf;
}
