//! O executor em Node como ele vai para uma VPS: os mesmos arquivos do app antigo, embutidos no executável, e a
//! impressão digital deles (um lugar com outra tem um executor antigo).

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;
use sha2::{Digest, Sha256};
use vesta_contract::{now, places::RunnerInfo};

use crate::ssh::quote;

macro_rules! file {
    ($name:literal) => {
        ($name, include_bytes!(concat!("../runner/", $name)).as_slice())
    };
}

/// (nome na pasta, conteúdo), na ordem em que o app antigo faz a impressão digital.
const FILES: [(&str, &[u8]); 5] = [
    file!("vesta-agent.cjs"),
    file!("scheduler.cjs"),
    file!("agents.cjs"),
    file!("privacy.cjs"),
    file!("judge-copy.cjs"),
];

pub fn hash() -> String {
    let mut digest = Sha256::new();
    for (name, body) in FILES {
        digest.update(name);
        digest.update(body);
    }
    digest.finalize().iter().take(6).map(|b| format!("{b:02x}")).collect()
}

/// Um programa Node, lido por `node -` lá, que grava os arquivos e o atalho `vesta-agent`, e responde a versão. Tudo
/// viaja dentro dele: nada precisa de aspas para o shell remoto.
pub fn writer(home: &str, node: &str, version: &str) -> String {
    let files: Vec<_> = FILES.iter().map(|(name, body)| json!([name, STANDARD.encode(body)])).collect();
    let info = RunnerInfo { version: version.into(), hash: hash(), at: now() };
    let shortcut = format!(
        "#!/bin/sh\n# Gerado pelo VeSTA: roda o executor de agents. Exemplo: vesta-agent list\n\
         exec {} \"$(dirname \"$0\")/vesta-agent.cjs\" \"$@\" --home {}\n",
        quote(node),
        quote(home)
    );
    let info = json!(info).to_string();
    format!(
        "const fs = require('fs'), path = require('path');\n\
         const dir = path.join({home}, 'runner');\n\
         fs.mkdirSync(dir, {{ recursive: true }});\n\
         for (const [name, b64] of {files}) fs.writeFileSync(path.join(dir, name), Buffer.from(b64, 'base64'));\n\
         fs.writeFileSync(path.join(dir, 'vesta-agent'), {shortcut}, {{ mode: 0o755 }});\n\
         fs.writeFileSync(path.join(dir, 'version.json'), {text});\n\
         console.log({text});\n",
        home = json!(home),
        files = json!(files),
        shortcut = json!(shortcut),
        text = json!(info),
    )
}
