//! O whisper.cpp num processo à parte, que lê um arquivo de áudio e escreve um de texto.

use std::{fs, process::Stdio, time::Duration};

use anyhow::{Context, Result, bail};
use tokio::time::timeout;

use crate::{install::Installed, wav};

const LIMIT: Duration = Duration::from_secs(180);
/// O que o whisper escreve quando não ouve fala.
const SILENCE: [&str; 4] = ["blank_audio", "silence", "música", "music"];

pub async fn run(engine: &Installed, samples: &[f32], language: &str) -> Result<String> {
    // A pasta some no fim, com o áudio dentro.
    let dir = tempfile::Builder::new().prefix("vesta-voice-").tempdir()?;
    let (audio, base) = (dir.path().join("audio.wav"), dir.path().join("audio"));
    fs::write(&audio, wav::encode(samples))?;
    let mut whisper = vesta_proc::command(&engine.exe);
    whisper
        .arg("-m")
        .arg(&engine.model)
        .arg("-f")
        .arg(&audio)
        .args(["-l", language, "-nt", "-np", "-otxt", "-of"])
        .arg(&base)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let status = timeout(LIMIT, whisper.status())
        .await
        .context("A transcrição demorou demais e foi cancelada")?
        .context("Não consegui iniciar o motor de voz")?;
    if !status.success() {
        bail!("A transcrição falhou ({status})");
    }
    Ok(clean(&fs::read_to_string(base.with_extension("txt")).unwrap_or_default()))
}

fn clean(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let bare = text.trim_matches(['[', ']', '(', ')', ' ']).to_lowercase();
    if SILENCE.contains(&bare.as_str()) { String::new() } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_text_comes_back_on_one_line_and_silence_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        // Um whisper de mentira: escreve no arquivo do último argumento.
        let engine = |text: &str| {
            let exe = dir.path().join("whisper.cmd");
            let script = format!(
                "@echo off\r\n:next\r\nif \"%~2\"==\"\" goto last\r\nshift\r\ngoto next\r\n:last\r\n(\r\n{text}\r\n)>\"%~1.txt\"\r\n"
            );
            fs::write(&exe, script).unwrap();
            Installed { exe, model: dir.path().join("m.bin"), name: "base".into() }
        };
        let said = run(&engine("echo  bom\r\necho dia"), &[0.0; 100], "pt").await.unwrap();
        assert_eq!(said, "bom dia");
        assert_eq!(run(&engine("echo [BLANK_AUDIO]"), &[0.0; 100], "pt").await.unwrap(), "");
    }
}
