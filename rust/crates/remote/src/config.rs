//! A configuração gravada em `record("remote")`, no mesmo formato do app antigo, e os aparelhos pareados.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use vesta_contract::{new_id, remote::RemoteBind, remote::RemoteDevice};

use crate::tokens;

pub const KEY: &str = "remote";
pub const DEFAULT_PORT: u16 = 47900;
const MAX_DEVICES: usize = 20;
const DAY: i64 = 24 * 60 * 60 * 1000;
/// Sem uso por 30 dias, ou 180 dias depois de parear: parear de novo.
const IDLE_TTL: i64 = 30 * DAY;
const ABSOLUTE_TTL: i64 = 180 * DAY;
const LAN_REMOVED: &str = "O modo \"Rede local (LAN)\" foi removido: era HTTP sem criptografia. O controle remoto \
    foi desligado; para usar o celular, instale o Tailscale e escolha \"Somente Tailscale\".";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub token_hash: String,
    pub created_at: i64,
    pub last_seen_at: i64,
}

impl Device {
    pub fn expired(&self, now: i64) -> bool {
        now - self.last_seen_at > IDLE_TTL || now - self.created_at > ABSOLUTE_TTL
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub enabled: bool,
    pub bind: Option<&'static str>,
    pub port: u16,
    pub devices: Vec<Device>,
    pub notice: String,
    /// A porta que o próprio VeSTA publicou com `tailscale serve`: a única publicação que ele pode desfazer.
    pub serve_owned_port: Option<u16>,
}

pub fn valid_port(port: u16) -> bool {
    port >= 1024
}

pub fn bind_id(bind: RemoteBind) -> &'static str {
    match bind {
        RemoteBind::Tailscale => "tailscale",
        RemoteBind::Localhost => "localhost",
    }
}

/// Nome de aparelho sem controles nem marcação, curto.
pub fn clean_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control() && !matches!(c, '<' | '>')).collect();
    let name: String = name.trim().chars().take(40).collect();
    if name.is_empty() { "Celular".into() } else { name }
}

impl Config {
    /// O que estiver gravado vira uma configuração bem formada; sem nada, desligado.
    pub fn read(raw: &Value) -> Self {
        let port =
            |key: &str| raw[key].as_u64().and_then(|p| u16::try_from(p).ok()).filter(|p| valid_port(*p));
        let lan = raw["bind"] == "lan";
        let bind = [RemoteBind::Tailscale, RemoteBind::Localhost]
            .map(bind_id)
            .into_iter()
            .find(|id| raw["bind"] == *id);
        let devices = raw["devices"].as_array().into_iter().flatten();
        Self {
            enabled: !lan && raw["enabled"] == true,
            bind,
            port: port("port").unwrap_or(DEFAULT_PORT),
            devices: devices
                .filter_map(|d| serde_json::from_value::<Device>(d.clone()).ok())
                .filter(|d| !d.id.is_empty() && !d.token_hash.is_empty())
                .map(|d| Device { name: clean_name(&d.name), ..d })
                .collect(),
            notice: if lan {
                LAN_REMOVED.into()
            } else {
                raw["notice"].as_str().unwrap_or_default().chars().take(400).collect()
            },
            serve_owned_port: port("serveOwnedPort"),
        }
    }

    /// Pareia um aparelho e devolve o token, que só o celular guarda.
    pub fn add_device(&mut self, name: &str, now: i64) -> Option<(Device, String)> {
        // Expirados nunca mais entram: não podem ocupar vaga.
        self.devices.retain(|d| !d.expired(now));
        if self.devices.len() >= MAX_DEVICES {
            return None;
        }
        let token = tokens::new_token();
        let device = Device {
            id: new_id(),
            name: clean_name(name),
            token_hash: tokens::hash(&token),
            created_at: now,
            last_seen_at: now,
        };
        self.devices.push(device.clone());
        Some((device, token))
    }

    /// O aparelho dono do token, expirado ou não. Sem saída antecipada.
    pub fn owner_of(&self, token: &str) -> Option<&Device> {
        if !(20..=200).contains(&token.len()) {
            return None;
        }
        let hash = tokens::hash(token);
        let mut found = None;
        for device in &self.devices {
            if tokens::same(&device.token_hash, &hash) {
                found = Some(device);
            }
        }
        found
    }

    pub fn view(&self, now: i64) -> Vec<RemoteDevice> {
        let view = |d: &Device| RemoteDevice {
            id: d.id.clone(),
            name: d.name.clone(),
            created_at: d.created_at,
            last_seen_at: d.last_seen_at,
            expired: d.expired(now),
        };
        self.devices.iter().map(view).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn off_by_default_and_the_lan_mode_is_turned_off() {
        let empty = Config::read(&Value::Null);
        assert!(!empty.enabled && empty.bind.is_none() && empty.port == DEFAULT_PORT);
        let lan = Config::read(&json!({ "enabled": true, "bind": "lan", "port": 80 }));
        assert!(!lan.enabled && lan.bind.is_none() && lan.port == DEFAULT_PORT);
        assert!(lan.notice.contains("removido"));
    }

    #[test]
    fn devices_from_the_old_app_keep_working_and_bad_ones_are_dropped() {
        let token = "t".repeat(43);
        let raw = json!({ "enabled": true, "bind": "localhost", "port": 5000, "devices": [
            { "id": "a", "name": "Pixel", "tokenHash": tokens::hash(&token), "createdAt": 1, "lastSeenAt": 2 },
            { "id": "sem-hash" },
        ]});
        let config = Config::read(&raw);
        assert_eq!(config.devices.len(), 1);
        assert_eq!(config.owner_of(&token).unwrap().name, "Pixel");
        assert!(config.owner_of(&"u".repeat(43)).is_none());
        assert_eq!(serde_json::to_value(&config).unwrap()["devices"][0], raw["devices"][0]);
    }

    #[test]
    fn a_token_is_stored_only_as_a_hash_and_expires() {
        let mut config = Config::read(&Value::Null);
        let (device, token) = config.add_device("  <Meu>\n celular  ", 0).unwrap();
        assert_eq!(device.name, "Meu celular");
        assert!(!serde_json::to_string(&config).unwrap().contains(&token));
        assert!(!device.expired(30 * DAY) && device.expired(30 * DAY + 1), "parado");
        let busy = Device { last_seen_at: 180 * DAY, ..device };
        assert!(!busy.expired(180 * DAY) && busy.expired(180 * DAY + 1), "idade");
    }

    #[test]
    fn expired_devices_free_their_slot_and_there_is_a_limit() {
        let mut config = Config::read(&Value::Null);
        for i in 0..MAX_DEVICES {
            assert!(config.add_device(&i.to_string(), 0).is_some());
        }
        assert!(config.add_device("mais um", 1).is_none());
        assert!(config.add_device("depois", 40 * DAY).is_some());
        assert_eq!(config.devices.len(), 1);
    }
}
