//! Baixa, a pedido da pessoa, o whisper.cpp oficial e um modelo. A versão, o endereço e o SHA-256 são fixos: um arquivo
//! diferente do esperado é descartado.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use vesta_contract::voice::{MODELS, VoiceEvent};

const RELEASE: &str = "b5907";
const ENGINE: Asset = Asset {
    url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
    sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
    bytes: 9_168_428,
};
const EXE: &str = "whisper-cli.exe";
const STATE: &str = "state.json";

struct Asset {
    url: &'static str,
    sha256: &'static str,
    bytes: u64,
}

fn model_asset(id: &str) -> Option<Asset> {
    let bytes = MODELS.iter().find(|m| m.id == id)?.bytes;
    let (url, sha256) = match id {
        "base" => (
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin",
            "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
        ),
        "small" => (
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin",
            "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
        ),
        _ => return None,
    };
    Some(Asset { url, sha256, bytes })
}

#[derive(Serialize, Deserialize)]
struct State {
    model: String,
    release: String,
}

/// O motor pronto para usar.
pub struct Installed {
    pub exe: PathBuf,
    pub model: PathBuf,
    pub name: String,
}

impl Installed {
    pub fn find(dir: &Path) -> Option<Self> {
        let State { model: name, .. } = serde_json::from_slice(&fs::read(dir.join(STATE)).ok()?).ok()?;
        model_asset(&name)?;
        let found = Self { exe: dir.join("bin").join(EXE), model: model_file(dir, &name), name };
        (found.exe.is_file() && found.model.is_file()).then_some(found)
    }
}

fn model_file(dir: &Path, id: &str) -> PathBuf {
    dir.join("models").join(format!("ggml-{id}.bin"))
}

pub async fn install(dir: &Path, model: &str, tell: impl Fn(VoiceEvent)) -> Result<()> {
    let asset = model_asset(model).context("Modelo de voz desconhecido")?;
    fs::create_dir_all(dir.join("models"))?;
    if !dir.join("bin").join(EXE).is_file() {
        let zip = dir.join("engine.zip");
        download(&ENGINE, &zip, |done, total| {
            tell(VoiceEvent::Installing { what: "Baixando o motor de voz", done, total });
        })
        .await?;
        let bin = dir.join("bin");
        tokio::task::spawn_blocking(move || {
            let unpacked = unpack(&zip, &bin);
            let _ = fs::remove_file(&zip);
            unpacked
        })
        .await??;
    }
    let file = model_file(dir, model);
    if !file.is_file() {
        download(&asset, &file, |done, total| {
            tell(VoiceEvent::Installing { what: "Baixando o modelo de voz", done, total });
        })
        .await?;
    }
    let state = State { model: model.into(), release: RELEASE.into() };
    fs::write(dir.join(STATE), serde_json::to_vec(&state)?)?;
    Ok(())
}

/// O arquivo só aparece com o nome final depois de conferido.
async fn download(asset: &Asset, file: &Path, tell: impl Fn(u64, u64)) -> Result<()> {
    let part = file.with_extension("part");
    let done = fetch(asset, &part, tell).await;
    match done {
        Ok(()) => Ok(fs::rename(&part, file)?),
        Err(error) => {
            let _ = fs::remove_file(&part);
            Err(error)
        }
    }
}

async fn fetch(asset: &Asset, part: &Path, tell: impl Fn(u64, u64)) -> Result<()> {
    let client = reqwest::Client::builder().https_only(true).read_timeout(Duration::from_secs(60)).build()?;
    let mut reply = client
        .get(asset.url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .context("Não deu para baixar o motor de voz. Veja a sua conexão.")?;
    let mut out = File::create(part)?;
    let (mut hash, mut done, mut told) = (Sha256::new(), 0, Instant::now());
    tell(0, asset.bytes);
    while let Some(chunk) = reply.chunk().await.context("O download foi interrompido")? {
        hash.update(&chunk);
        out.write_all(&chunk)?;
        done += chunk.len() as u64;
        if told.elapsed() > Duration::from_millis(250) {
            told = Instant::now();
            tell(done, asset.bytes);
        }
    }
    let sum: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if sum != asset.sha256 {
        bail!("O arquivo baixado não confere com o esperado (SHA-256). Nada foi instalado.");
    }
    Ok(())
}

/// Só os executáveis e as bibliotecas, direto na pasta: o zip pode trazê-los dentro de outra.
fn unpack(zip: &Path, bin: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(zip)?)?;
    fs::create_dir_all(bin)?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let name = entry.enclosed_name().and_then(|p| Some(p.file_name()?.to_owned()));
        let Some(name) = name.filter(|_| entry.is_file()) else { continue };
        let ext = Path::new(&name).extension().unwrap_or_default().to_ascii_lowercase();
        if ext == "exe" || ext == "dll" {
            io::copy(&mut entry, &mut File::create(bin.join(&name))?)?;
        }
    }
    if !bin.join(EXE).is_file() {
        bail!("O pacote do motor de voz não traz o {EXE}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_programs_leave_the_zip_and_stay_in_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("engine.zip");
        let mut zip = zip::ZipWriter::new(File::create(&file).unwrap());
        for name in ["Release/whisper-cli.exe", "Release/ggml.dll", "Release/leia.txt", "../fora.exe"] {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(b"x").unwrap();
        }
        zip.finish().unwrap();
        let bin = dir.path().join("bin");
        unpack(&file, &bin).unwrap();
        let mut names: Vec<_> = fs::read_dir(&bin).unwrap().map(|e| e.unwrap().file_name()).collect();
        names.sort();
        assert_eq!(names, ["ggml.dll", "whisper-cli.exe"]);
        assert!(!dir.path().join("fora.exe").exists());
    }

    #[test]
    fn it_is_installed_only_with_the_engine_and_the_model_in_place() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(STATE), r#"{"model":"base","release":"b5907"}"#).unwrap();
        assert!(Installed::find(dir.path()).is_none());
        for file in ["bin/whisper-cli.exe", "models/ggml-base.bin"] {
            let file = dir.path().join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "x").unwrap();
        }
        assert_eq!(Installed::find(dir.path()).unwrap().name, "base");
    }
}
