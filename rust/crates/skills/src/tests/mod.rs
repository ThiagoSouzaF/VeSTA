//! Testes do serviço pelo hub, com pastas temporárias, rede falsa e IA falsa.

mod skills;
mod systems;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result, bail};
use futures::{FutureExt, future::BoxFuture};
use serde_json::{Value, json};
use vesta_contract::{
    ai::{AskAi, Connection, Connections, Provider},
    chat::ChatHead,
};
use vesta_hub::Hub;
use vesta_store::Store;

use crate::{Outside, disk, github::Net, mount_with, native::Homes};

pub fn skill(name: &str, description: &str, body: &str) -> String {
    format!("---\nname: {name}\ndescription: {description}\n---\n\n# {name}\n\n{body}\n")
}

pub fn write(file: &Path, text: &str) {
    disk::write(file, text.as_bytes()).unwrap();
}

/// Um repositório falso: caminho -> conteúdo.
#[derive(Clone, Default)]
pub struct FakeNet(pub HashMap<String, String>);

impl Net for FakeNet {
    fn json<'a>(&'a self, endpoint: &'a str) -> BoxFuture<'a, Result<Value>> {
        let reply = if endpoint.contains("/git/trees/") {
            let tree: Vec<Value> =
                self.0.iter().map(|(p, t)| json!({"type": "blob", "path": p, "size": t.len()})).collect();
            json!({ "tree": tree })
        } else if endpoint.contains("/commits/") {
            json!({ "sha": "c".repeat(40) })
        } else {
            json!({ "default_branch": "main", "license": { "spdx_id": "MIT" } })
        };
        async move { Ok(reply) }.boxed()
    }

    fn raw<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str, path: &'a str) -> BoxFuture<'a, Result<String>> {
        async move { self.0.get(path).cloned().context("não existe") }.boxed()
    }
}

pub struct World {
    pub hub: Hub,
    pub store: Store,
    /// O que a IA falsa responde; vazio é um erro de login.
    pub reply: Arc<Mutex<String>>,
    pub dir: tempfile::TempDir,
}

impl World {
    pub fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    pub fn chat(&self, id: &str, provider: Provider) {
        let chat = ChatHead { id: id.into(), provider, ..Default::default() };
        self.store.save_chat(&chat).unwrap();
    }
}

/// Monta o serviço depois de `prepare` pôr o que já existe no disco.
pub fn world_with(net: FakeNet, prepare: impl FnOnce(&Path)) -> World {
    let dir = tempfile::tempdir().unwrap();
    prepare(dir.path());
    let hub = Hub::new(tokio::runtime::Handle::current());
    let store = Store::open(&dir.path().join("vesta.db")).unwrap();
    let reply = Arc::new(Mutex::new(String::new()));
    let answer = reply.clone();
    hub.serve(move |_: AskAi| {
        let text = answer.lock().unwrap().clone();
        async move {
            if text.is_empty() {
                bail!("Sem login");
            }
            Ok(text)
        }
    });
    hub.serve(|_: Connections| async {
        let installed = |provider| Connection { provider, exe: Some("x.exe".into()), ..Default::default() };
        Ok(vec![installed(Provider::Claude), installed(Provider::Codex)])
    });
    let outside = Outside {
        homes: Homes { claude: dir.path().join("claude"), codex: dir.path().join("codex") },
        temp: dir.path().join("temp"),
        net: Arc::new(net),
    };
    mount_with(&hub, &store, &dir.path().join("data"), &dir.path().join("bundled"), outside);
    World { hub, store, reply, dir }
}

pub fn world() -> World {
    world_with(FakeNet::default(), |_| {})
}
