//! O registro `backup` do banco: a configuração e o resultado da última execução moram juntos, como no app Electron.

use anyhow::Result;
use serde::Serialize;
use serde_json::{Map, Value};
use vesta_contract::backup::{Auto, BackupConfig, KEEP, LastRun};
use vesta_store::Store;

pub const RECORD: &str = "backup";

fn record(store: &Store) -> Result<Map<String, Value>> {
    Ok(store.record(RECORD)?.unwrap_or_default())
}

/// Grava só os campos de `patch`; o resto do registro fica como está.
pub fn patch(store: &Store, patch: &impl Serialize) -> Result<()> {
    let mut all = record(store)?;
    if let Value::Object(fields) = serde_json::to_value(patch)? {
        all.extend(fields);
    }
    store.save_record(RECORD, &all)
}

pub fn load(store: &Store) -> Result<(BackupConfig, LastRun)> {
    let value = Value::Object(record(store)?);
    let mut config: BackupConfig = serde_json::from_value(value.clone()).unwrap_or_default();
    if !KEEP.contains(&config.keep) {
        config.keep = BackupConfig::default().keep;
    }
    Ok((config, serde_json::from_value(value).unwrap_or_default()))
}

/// Grava o que a pessoa escolhe na tela (nunca os resultados, que a tela pode ter lido há tempo).
pub fn save(store: &Store, mut config: BackupConfig) -> Result<()> {
    if !KEEP.contains(&config.keep) {
        config.keep = BackupConfig::default().keep;
    }
    config.extra.clear();
    patch(store, &config)
}

/// Está na hora de um backup automático? `last` é o último que deu certo.
pub fn due(auto: Auto, last: i64, now: i64) -> bool {
    const DAY: i64 = 24 * 3600 * 1000;
    let every = match auto {
        Auto::Off => return false,
        Auto::Daily => DAY,
        Auto::Weekly => 7 * DAY,
    };
    last == 0 || now - last >= every
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_backups_follow_the_interval() {
        let (day, now) = (24 * 3600 * 1000, 1_800_000_000_000);
        assert!(due(Auto::Daily, 0, now) && due(Auto::Daily, now - day, now));
        assert!(!due(Auto::Daily, now - day + 1000, now));
        assert!(!due(Auto::Weekly, now - 3 * day, now));
        assert!(!due(Auto::Off, 0, now));
    }

    #[test]
    fn an_old_or_odd_record_reads_with_defaults_and_saving_keeps_the_results() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("vesta.db")).unwrap();
        let old =
            serde_json::json!({ "folder": "D:\\b", "auto": "hourly", "keep": 7, "lastAt": 5, "novo": 1 });
        store.save_record(RECORD, &old).unwrap();
        let (config, last) = load(&store).unwrap();
        assert_eq!(
            (config.folder.as_str(), config.auto, config.keep, config.drive),
            ("D:\\b", Auto::Daily, 10, true)
        );
        assert_eq!(last.last_at, 5);
        save(&store, BackupConfig { keep: 3, ..BackupConfig::default() }).unwrap();
        let (config, last) = load(&store).unwrap();
        assert_eq!((config.keep, last.last_at, config.extra["novo"].as_i64()), (3, 5, Some(1)));
    }
}
