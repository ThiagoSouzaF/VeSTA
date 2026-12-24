//! O que dura com o controle remoto ligado ou não: a configuração, os aparelhos, os códigos e as aprovações.

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard},
};

use serde_json::Value;
use vesta_contract::{Event, event::Domain, now};
use vesta_hub::Hub;
use vesta_store::Store;

use crate::{
    approvals::Approvals,
    config::{Config, Device, KEY},
    refusal::{Refusal, log},
    server::Timings,
    tokens::Codes,
};

/// Parado por isto, o próximo uso de um aparelho é uma sessão nova e vira aviso.
const SESSION_GAP: i64 = 15 * 60 * 1000;
/// O último uso vai para o disco no máximo uma vez por minuto.
const SAVE_SEEN: i64 = 60 * 1000;

#[derive(Default)]
pub struct Activity {
    /// O último aviso para a tela.
    pub text: String,
    used: HashMap<String, i64>,
    saved: i64,
}

pub struct Core {
    pub hub: Hub,
    store: Store,
    config: Mutex<Config>,
    codes: Mutex<Codes>,
    activity: Mutex<Activity>,
    pub approvals: Approvals,
    /// Por quest: a assinatura das etapas em acesso completo que já tiveram o "sim".
    quests: Mutex<HashMap<String, String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Core {
    pub fn load(hub: &Hub, store: &Store, times: Timings) -> anyhow::Result<Self> {
        let saved: Value = store.record(KEY)?.unwrap_or_default();
        Ok(Self {
            hub: hub.clone(),
            store: store.clone(),
            config: Mutex::new(Config::read(&saved)),
            codes: Mutex::default(),
            activity: Mutex::default(),
            approvals: Approvals::new(hub.clone(), times.approval),
            quests: Mutex::default(),
        })
    }

    pub fn approve_quest(&self, id: &str, signature: String) {
        lock(&self.quests).insert(id.into(), signature);
    }

    pub fn quest_approval(&self, id: &str) -> Option<String> {
        lock(&self.quests).get(id).cloned()
    }

    pub fn config(&self) -> Config {
        lock(&self.config).clone()
    }

    pub fn changed(&self) {
        self.hub.emit(Event::Changed(Domain::Remote));
    }

    fn save(&self, config: &Config) -> anyhow::Result<()> {
        self.store.save_record(KEY, config)
    }

    /// Muda a configuração e grava.
    pub fn update<T>(&self, change: impl FnOnce(&mut Config) -> T) -> anyhow::Result<T> {
        let mut config = lock(&self.config);
        let out = change(&mut config);
        self.save(&config)?;
        Ok(out)
    }

    pub fn create_code(&self) -> (String, i64) {
        lock(&self.codes).create(now())
    }

    pub fn redeem(&self, code: &str) -> bool {
        lock(&self.codes).redeem(code, now())
    }

    pub fn forget_codes(&self) {
        lock(&self.codes).clear();
    }

    pub fn owner_of(&self, token: &str) -> Option<Device> {
        lock(&self.config).owner_of(token).cloned()
    }

    pub fn device(&self, id: &str) -> Option<Device> {
        lock(&self.config).devices.iter().find(|d| d.id == id).cloned()
    }

    pub fn activity(&self) -> String {
        lock(&self.activity).text.clone()
    }

    fn notice(&self, text: String) {
        lock(&self.activity).text = text;
        self.changed();
    }

    pub fn add_device(&self, name: &str, ip: &str) -> Result<(Device, String), Refusal> {
        let full = "Limite de aparelhos atingido. Revogue algum no desktop.";
        let (device, token) =
            self.update(|c| c.add_device(name, now()))?.ok_or_else(|| Refusal::new(422, full))?;
        lock(&self.activity).used.insert(device.id.clone(), now());
        self.notice(format!("Aparelho \"{}\" ({ip}) pareado com o controle remoto.", device.name));
        Ok((device, token))
    }

    /// Renova o "último uso" de um aparelho.
    pub fn seen(&self, id: &str) {
        let time = now();
        let mut config = lock(&self.config);
        let Some(device) = config.devices.iter_mut().find(|d| d.id == id) else { return };
        device.last_seen_at = time;
        let mut activity = lock(&self.activity);
        if time - activity.saved > SAVE_SEEN {
            activity.saved = time;
            drop(activity);
            if let Err(e) = self.save(&config) {
                log(&format!("último uso não gravado: {e:#}"));
            }
        }
    }

    /// Um uso autenticado. Depois de um tempo parado, a pessoa no computador é avisada.
    pub fn touch(&self, id: &str, ip: &str) {
        self.seen(id);
        let previous = lock(&self.activity).used.insert(id.into(), now());
        if previous.is_none_or(|t| now() - t > SESSION_GAP)
            && let Some(device) = self.device(id)
        {
            self.notice(format!("O aparelho \"{}\" ({ip}) começou a usar o controle remoto.", device.name));
        }
    }
}
