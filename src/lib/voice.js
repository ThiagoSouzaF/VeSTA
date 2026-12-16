// Pure logic of voice input (recording -> 16 kHz WAV -> text in the box). No DOM, so the unit tests load it directly.
export const TARGET_RATE = 16000;
export const MAX_SECONDS = 120;

// Linear resampling of mono samples; averages when going down so high frequencies do not alias too badly.
export function resample(samples, from, to = TARGET_RATE) {
  if (!samples.length || from === to) return Float32Array.from(samples);
  const ratio = from / to;
  const out = new Float32Array(Math.max(1, Math.floor(samples.length / ratio)));
  for (let i = 0; i < out.length; i++) {
    const a = i * ratio,
      b = Math.min(samples.length, (i + 1) * ratio);
    if (ratio > 1) {
      let sum = 0,
        n = 0;
      for (let j = Math.floor(a); j < Math.ceil(b); j++, n++) sum += samples[j];
      out[i] = n ? sum / n : 0;
    } else {
      const j = Math.floor(a),
        f = a - j;
      out[i] = samples[j] * (1 - f) + (samples[Math.min(j + 1, samples.length - 1)] ?? 0) * f;
    }
  }
  return out;
}

// WAV PCM16 mono (44-byte header).
export function encodeWav(samples, rate = TARGET_RATE) {
  const bytes = new Uint8Array(44 + samples.length * 2);
  const v = new DataView(bytes.buffer);
  const tag = (at, s) => [...s].forEach((c, i) => v.setUint8(at + i, c.charCodeAt(0)));
  tag(0, 'RIFF');
  v.setUint32(4, 36 + samples.length * 2, true);
  tag(8, 'WAVEfmt ');
  v.setUint32(16, 16, true);
  v.setUint16(20, 1, true); // PCM
  v.setUint16(22, 1, true); // mono
  v.setUint32(24, rate, true);
  v.setUint32(28, rate * 2, true);
  v.setUint16(32, 2, true);
  v.setUint16(34, 16, true);
  tag(36, 'data');
  v.setUint32(40, samples.length * 2, true);
  for (let i = 0; i < samples.length; i++) {
    const s = Math.max(-1, Math.min(1, samples[i]));
    v.setInt16(44 + i * 2, s < 0 ? s * 0x8000 : s * 0x7fff, true);
  }
  return bytes;
}

export function concatChunks(chunks) {
  const out = new Float32Array(chunks.reduce((n, c) => n + c.length, 0));
  let at = 0;
  for (const c of chunks) {
    out.set(c, at);
    at += c.length;
  }
  return out;
}

// Root-mean-square of a block, 0..1 on a meter that shows speech clearly.
export function level(block) {
  if (!block.length) return 0;
  let sum = 0;
  for (let i = 0; i < block.length; i++) sum += block[i] * block[i];
  return Math.min(1, Math.sqrt(sum / block.length) * 4);
}

export const formatTime = (s) => Math.floor(s / 60) + ':' + String(Math.floor(s % 60)).padStart(2, '0');

// Puts `insert` at the selection of `text`, with a space on a side that would glue words. Returns the new text and caret.
export function insertAtCursor(text, insert, start = text.length, end = start) {
  const s = Math.max(0, Math.min(start, text.length)),
    e = Math.max(s, Math.min(end, text.length));
  const piece = String(insert || '').trim();
  if (!piece) return { text, caret: s };
  const before = text.slice(0, s),
    after = text.slice(e);
  const lead = before && !/\s$/.test(before) ? ' ' : '';
  const trail = after && !/^[\s.,;:!?)]/.test(after) ? ' ' : '';
  const added = lead + piece + trail;
  return { text: before + added + after, caret: before.length + lead.length + piece.length + trail.length };
}

// The CLIs that have a voice mode of their own in the interactive terminal (the chat runs them without a terminal).
export const NATIVE_VOICE = {
  claude: { command: '/voice', notice: 'No terminal, digite /voice (ditado: segure Espaço para falar)' },
  codex: { command: '/voice', notice: 'No terminal, digite /voice (conversa falada)' },
};
export const nativeVoice = (provider) => NATIVE_VOICE[provider] || null;

// Message for a failed getUserMedia / recording.
export function micError(e) {
  const name = e?.name || '';
  if (name === 'NotAllowedError' || name === 'SecurityError') return 'O microfone não foi liberado.';
  if (name === 'NotFoundError' || name === 'OverconstrainedError') return 'Nenhum microfone encontrado.';
  if (name === 'NotReadableError') return 'O microfone está em uso por outro programa.';
  return e?.message || 'Não consegui usar o microfone.';
}

// What the installation is doing, from a `voice-install` event.
export function installLabel(e) {
  if (!e) return 'Preparando…';
  if (e.stage === 'unpack') return 'Descompactando o motor…';
  return e.stage === 'model' ? 'Baixando o modelo de voz…' : 'Baixando o motor de voz…';
}

// Spoken language for the transcription: 'pt' unless the person chose auto-detection (kept on this machine only).
export const VOICE_LANGS = [
  ['pt', 'Português'],
  ['auto', 'Detectar o idioma'],
];
const LANG_KEY = 'vesta.voiceLang';
export const getVoiceLang = (store = globalThis.localStorage) => (store?.getItem(LANG_KEY) === 'auto' ? 'auto' : 'pt');
export const setVoiceLang = (lang, store = globalThis.localStorage) =>
  store?.setItem(LANG_KEY, lang === 'auto' ? 'auto' : 'pt');
