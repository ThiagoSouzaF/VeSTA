//! As VPS como ficam gravadas, e o que cada chamada por SSH diz sobre elas.

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use vesta_contract::{
    Extra, now,
    places::{OFFLINE, RunnerInfo, Target},
};

use crate::{Ctx, not_here, remote::Remote, ssh::Offline};

const KIND: &str = "places";
/// O mesmo nome do app antigo, para a escolha importada valer.
const AUTO: &str = "placesAuto";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Snapshot {
    /// Como o executor de lá listou: guardado inteiro, para nada se perder.
    pub list: Vec<Value>,
    pub at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Place {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    /// A pasta `.vesta-agents` lá.
    pub home: String,
    pub node: String,
    pub path: String,
    pub os: String,
    pub kind: String,
    pub scheduler: String,
    pub linger: Option<bool>,
    pub user: String,
    /// `{ "claude": { "exe": "..." } }`, o que o executor de lá recebe.
    pub ais: Map<String, Value>,
    pub runner: Option<RunnerInfo>,
    pub online: Option<bool>,
    pub seen: Option<i64>,
    pub error: String,
    pub snapshot: Option<Snapshot>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Place {
    pub fn target(&self) -> Result<Target> {
        Target::new(&self.host, self.port)
    }

    pub fn is_online(&self) -> bool {
        self.online != Some(false)
    }
}

impl Ctx {
    pub fn all(&self) -> Result<Vec<Place>> {
        let items: Vec<Value> = self.store.docs(KIND)?;
        Ok(items
            .into_iter()
            .filter_map(|item| {
                serde_json::from_value(item).map_err(|e| eprintln!("Lugar ilegível: {e}")).ok()
            })
            .collect())
    }

    pub fn vps(&self, id: &str) -> Result<Place> {
        not_here(id)?;
        self.store.doc(KIND, id)?.context("Lugar não encontrado")
    }

    pub fn save(&self, place: &Place) -> Result<()> {
        self.store.save_doc(KIND, &place.id, place)
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        self.store.delete_doc(KIND, id)
    }

    /// Lê, muda e grava um lugar sem que outro pedido entre no meio. Um lugar já esquecido não volta.
    pub fn edit(&self, id: &str, change: impl FnOnce(&mut Place)) -> Result<()> {
        let _disk = self.disk.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(mut place) = self.store.doc::<Place>(KIND, id)? {
            change(&mut place);
            self.save(&place)?;
        }
        Ok(())
    }

    pub fn auto(&self) -> Result<bool> {
        Ok(self.store.record(AUTO)?.unwrap_or(true))
    }

    pub fn set_auto(&self, on: bool) -> Result<()> {
        self.store.save_record(AUTO, &on)?;
        self.changed();
        Ok(())
    }

    pub fn remote(&self, place: &Place) -> Result<Remote> {
        Ok(Remote {
            ssh: self.ssh.clone(),
            target: place.target()?,
            home: place.home.clone(),
            node: place.node.clone(),
        })
    }

    /// Toda chamada diz se o lugar respondeu; um fora do ar fica com a última lista.
    pub fn heard<T>(&self, id: &str, result: Result<T>) -> Result<T> {
        let offline = result.as_ref().err().and_then(|e| e.downcast_ref::<Offline>()).map(|o| o.0.clone());
        match offline {
            None => {
                if result.is_ok() {
                    self.edit(id, |p| {
                        (p.online, p.seen, p.error) = (Some(true), Some(now()), String::new());
                    })?;
                }
                result
            }
            Some(why) => {
                let was = self.vps(id)?;
                self.edit(id, |p| (p.online, p.error) = (Some(false), why.clone()))?;
                if was.is_online() {
                    self.changed();
                }
                Err(anyhow!("{OFFLINE} com {}: {why}", was.name))
            }
        }
    }
}
