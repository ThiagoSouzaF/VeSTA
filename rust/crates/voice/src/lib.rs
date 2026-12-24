//! Ditado: grava o microfone e transcreve com o whisper.cpp neste computador. O áudio nunca sai daqui.

mod install;
mod record;
mod transcribe;
mod wav;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context, Result, bail};
use vesta_contract::{Event, event::Domain, settings::GetSettings, voice::*};
use vesta_hub::Hub;

use install::Installed;
use record::Recording;

pub fn mount(hub: &Hub, data_dir: &Path) {
    let voice = Arc::new(Service {
        hub: hub.clone(),
        dir: data_dir.join("voice"),
        installing: AtomicBool::new(false),
        recording: Mutex::default(),
    });
    macro_rules! serve {
        ($request:ty, $handler:expr) => {{
            let voice = voice.clone();
            hub.serve(move |request: $request| {
                let voice = voice.clone();
                async move { $handler(&voice, request).await }
            });
        }};
    }
    serve!(GetVoice, async |v: &Service, _| Ok(v.status()));
    serve!(InstallVoice, async |v: &Service, r: InstallVoice| v.install(&r.0).await);
    serve!(RemoveVoice, async |v: &Service, _| v.remove());
    serve!(StartRecording, async |v: &Service, _| v.record().await);
    serve!(Transcribe, async |v: &Service, _| v.transcribe().await);
    serve!(CancelRecording, async |v: &Service, _| {
        v.recording().take();
        Ok(())
    });
    hub.on_stop(move || async move { drop(voice.recording().take()) });
}

struct Service {
    hub: Hub,
    /// O motor, os modelos e qual deles vale. A mesma pasta que a versão em Electron usava.
    dir: PathBuf,
    installing: AtomicBool,
    recording: Mutex<Option<Recording>>,
}

impl Service {
    fn recording(&self) -> MutexGuard<'_, Option<Recording>> {
        self.recording.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn status(&self) -> Voice {
        Voice {
            model: Installed::find(&self.dir).map(|i| i.name),
            installing: self.installing.load(Ordering::Relaxed),
        }
    }

    async fn install(&self, model: &str) -> Result<()> {
        if self.installing.swap(true, Ordering::Relaxed) {
            bail!("O motor de voz já está sendo baixado");
        }
        self.changed();
        let done = install::install(&self.dir, model, |event| self.hub.emit(Event::Voice(event))).await;
        self.installing.store(false, Ordering::Relaxed);
        self.changed();
        done
    }

    fn remove(&self) -> Result<()> {
        if self.installing.load(Ordering::Relaxed) {
            bail!("Aguarde a instalação terminar");
        }
        if self.dir.exists() {
            fs::remove_dir_all(&self.dir).context("Não deu para remover o motor de voz")?;
        }
        self.changed();
        Ok(())
    }

    async fn record(&self) -> Result<()> {
        if self.recording().is_some() {
            bail!("O microfone já está gravando");
        }
        let hub = self.hub.clone();
        let recording = Recording::start(move |event| hub.emit(Event::Voice(event))).await?;
        *self.recording() = Some(recording);
        Ok(())
    }

    async fn transcribe(&self) -> Result<String> {
        let recording = self.recording().take().context("O microfone não está gravando")?;
        let samples = tokio::task::spawn_blocking(|| recording.finish()).await?;
        // Menos de 0,3 s é um clique sem querer.
        if samples.len() < wav::RATE as usize * 3 / 10 {
            return Ok(String::new());
        }
        let installed = Installed::find(&self.dir)
            .context("O motor de voz não está instalado. Baixe-o em Preferências > Voz.")?;
        let settings = self.hub.ask(GetSettings).await?;
        let auto = settings.extra.get(LANGUAGE).is_some_and(|l| l == "auto");
        transcribe::run(&installed, &samples, if auto { "auto" } else { "pt" }).await
    }

    fn changed(&self) {
        self.hub.emit(Event::Changed(Domain::Voice));
    }
}
