//! As amostras do microfone no formato que o whisper lê: 16 kHz, mono, PCM de 16 bits.

pub const RATE: u32 = 16_000;

/// Na descida, tira a média das amostras de cada passo para os agudos não virarem ruído.
pub fn resample(samples: &[f32], from: u32) -> Vec<f32> {
    if from == RATE || samples.is_empty() {
        return samples.to_vec();
    }
    let ratio = f64::from(from) / f64::from(RATE);
    let count = (samples.len() as f64 / ratio) as usize;
    let at = |i: usize| samples[i.min(samples.len() - 1)];
    (0..count)
        .map(|i| {
            let start = i as f64 * ratio;
            let first = start as usize;
            if ratio > 1.0 {
                let last = ((start + ratio).ceil() as usize).min(samples.len()).max(first + 1);
                let block = &samples[first..last];
                block.iter().sum::<f32>() / block.len() as f32
            } else {
                let part = (start - first as f64) as f32;
                at(first) * (1.0 - part) + at(first + 1) * part
            }
        })
        .collect()
}

pub fn encode(samples: &[f32]) -> Vec<u8> {
    let bytes = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes()); // PCM
    out.extend(1u16.to_le_bytes()); // mono
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    out.extend(samples.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()));
    out
}

/// O volume de um trecho, de 0 a 1, numa escala em que a fala aparece bem.
pub fn level(block: &[f32]) -> f32 {
    if block.is_empty() {
        return 0.0;
    }
    let power = block.iter().map(|s| s * s).sum::<f32>() / block.len() as f32;
    (power.sqrt() * 4.0).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_of_any_microphone_becomes_a_second_at_16_khz() {
        for rate in [8_000, 16_000, 44_100, 48_000] {
            let out = resample(&vec![0.5; rate as usize], rate);
            assert!(out.len().abs_diff(RATE as usize) <= 1, "{rate}: {}", out.len());
            assert!(out.iter().all(|s| (s - 0.5).abs() < 1e-6));
        }
    }

    #[test]
    fn the_wav_header_counts_the_samples() {
        let wav = encode(&[0.0, 2.0, -1.0]);
        assert_eq!(wav.len(), 50);
        assert_eq!(wav[40..44], 6u32.to_le_bytes());
        assert_eq!(wav[46..48], 32767i16.to_le_bytes(), "o que passa do limite é cortado");
    }
}
