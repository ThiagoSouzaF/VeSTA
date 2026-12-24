//! O microfone. O stream de áudio não pode mudar de thread, então cada gravação tem a sua.

use std::{
    sync::{
        Arc, Mutex,
        mpsc::{self, RecvTimeoutError},
    },
    thread::JoinHandle,
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use cpal::{
    Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use tokio::sync::oneshot;
use vesta_contract::voice::{MAX_SECONDS, VoiceEvent};

use crate::wav;

/// De quanto em quanto tempo a tela sabe do volume.
const TICK: Duration = Duration::from_millis(100);

type Samples = Arc<Mutex<Vec<f32>>>;

/// Uma gravação em andamento. Soltar fecha o microfone e joga o áudio fora.
pub struct Recording {
    stop: mpsc::Sender<()>,
    thread: JoinHandle<Vec<f32>>,
}

impl Recording {
    pub async fn start(tell: impl Fn(VoiceEvent) + Send + 'static) -> Result<Self> {
        let (stop, stopped) = mpsc::channel();
        let (ready, opened) = oneshot::channel();
        let thread = std::thread::spawn(move || {
            let samples = Samples::default();
            // O stream grava até sair de escopo.
            let (_stream, rate) = match open(samples.clone()) {
                Ok(open) => open,
                Err(error) => {
                    let _ = ready.send(Err(error));
                    return Vec::new();
                }
            };
            let _ = ready.send(Ok(()));
            watch(&samples, rate, &stopped, tell);
            let samples = samples.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            wav::resample(&samples, rate)
        });
        opened.await.context("O microfone parou de responder")??;
        Ok(Self { stop, thread })
    }

    /// Fecha o microfone e entrega o que foi gravado, a 16 kHz.
    pub fn finish(self) -> Vec<f32> {
        drop(self.stop);
        self.thread.join().unwrap_or_default()
    }
}

/// Informa o volume até alguém soltar o outro lado.
fn watch(samples: &Samples, rate: u32, stopped: &mpsc::Receiver<()>, tell: impl Fn(VoiceEvent)) {
    let mut seen = 0;
    while stopped.recv_timeout(TICK) == Err(RecvTimeoutError::Timeout) {
        let event = {
            let samples = samples.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let level = wav::level(&samples[seen..]);
            seen = samples.len();
            VoiceEvent::Recording { seconds: seen as u32 / rate, level }
        };
        tell(event);
    }
}

fn open(samples: Samples) -> Result<(Stream, u32)> {
    let device = cpal::default_host().default_input_device().context("Nenhum microfone encontrado")?;
    let supported = device.default_input_config().map_err(explain)?;
    let (format, config) = (supported.sample_format(), supported.config());
    let stream = match format {
        SampleFormat::F32 => listen::<f32>(&device, &config, samples),
        SampleFormat::I16 => listen::<i16>(&device, &config, samples),
        SampleFormat::I32 => listen::<i32>(&device, &config, samples),
        SampleFormat::U8 => listen::<u8>(&device, &config, samples),
        other => bail!("O microfone usa um formato que o VeSTA não conhece ({other})"),
    }?;
    stream.play().map_err(explain)?;
    Ok((stream, config.sample_rate.0))
}

/// Junta os canais em um e guarda até o limite de tempo.
fn listen<T>(device: &Device, config: &StreamConfig, samples: Samples) -> Result<Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels.max(1));
    let limit = config.sample_rate.0 as usize * MAX_SECONDS as usize;
    let push = move |data: &[T], _: &cpal::InputCallbackInfo| {
        let mut samples = samples.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let room = limit.saturating_sub(samples.len());
        let mono = data
            .chunks_exact(channels)
            .map(|frame| frame.iter().map(|&s| f32::from_sample_(s)).sum::<f32>() / channels as f32);
        samples.extend(mono.take(room));
    };
    // Um microfone desconectado para de mandar amostras: o que já foi dito continua valendo.
    device.build_input_stream(config, push, |_| {}, None).map_err(explain)
}

fn explain(error: impl std::fmt::Display) -> anyhow::Error {
    anyhow!(
        "Não deu para usar o microfone. Veja se ele está ligado e liberado em Configurações do Windows > Privacidade > \
         Microfone ({error})"
    )
}
