// Local speech to text: whisper.cpp run as a child process, nothing leaves the PC.
//   createVoiceEngine({ dir }) -> { status(), transcribe({ wav, lang }), paths(), remove() }
// <dir> holds what install.cjs put there: bin/whisper-cli.exe (+ its DLLs), models/ggml-<model>.bin, state.json.
// VESTA_VOICE_EXE points to a fake whisper for the tests (a .js/.cjs script runs with node); the packaged app ignores it.
const fs = require('node:fs'),
  os = require('node:os'),
  path = require('node:path'),
  crypto = require('node:crypto');
const { spawn } = require('node:child_process');
const { childEnv } = require('../app/privacy.cjs');
const { kill } = require('../util/proc.cjs');
const { UserError } = require('../app/errors.cjs');
const { tail } = require('../util/text.cjs');

const MAX_SECONDS = 120;
const WAV_MAX_BYTES = 44 + MAX_SECONDS * 16000 * 2 + 64000; // PCM16 mono 16 kHz, plus a little slack
const TIMEOUT_MS = 3 * 60 * 1000;
const LANGS = ['pt', 'en', 'es', 'fr', 'de', 'it', 'auto'];
const BLANK = /^\[?\s*(blank_audio|silence|música|music)\s*\]?$/i;

// Whisper's command line: no timestamps, no progress, text file next to `base`.
function whisperArgs({ model, wav, lang = 'pt', base }) {
  return ['-m', model, '-f', wav, '-l', LANGS.includes(lang) ? lang : 'auto', '-nt', '-np', '-otxt', '-of', base];
}
const isScript = (exe) => /\.(c|m)?js$/i.test(exe);

function createVoiceEngine({
  dir,
  env = process.env,
  isPackaged = false,
  tmp = os.tmpdir(),
  timeoutMs = TIMEOUT_MS,
  spawnFn = spawn,
  killFn = kill,
} = {}) {
  const override = !isPackaged && env.VESTA_VOICE_EXE ? env.VESTA_VOICE_EXE : null;
  const stateFile = path.join(dir, 'state.json');
  const readState = () => {
    try {
      return JSON.parse(fs.readFileSync(stateFile, 'utf8'));
    } catch {
      return {};
    }
  };
  const modelName = () => readState().model;
  const paths = () => {
    const model = modelName();
    return {
      exe: override || path.join(dir, 'bin', 'whisper-cli.exe'),
      model: model ? path.join(dir, 'models', 'ggml-' + model + '.bin') : override ? path.join(dir, 'fake.bin') : null,
    };
  };
  const status = () => {
    const p = paths();
    const installed = !!(p.exe && fs.existsSync(p.exe) && (override || (p.model && fs.existsSync(p.model))));
    return { installed, model: installed ? modelName() || (override ? 'base' : null) : null };
  };

  async function transcribe({ wav, lang = 'pt' } = {}) {
    const bytes = wav instanceof Uint8Array ? wav : null;
    if (
      !bytes ||
      bytes.length < 44 ||
      bytes.length > WAV_MAX_BYTES ||
      Buffer.from(bytes.subarray(0, 4)).toString() !== 'RIFF'
    )
      throw new UserError('Áudio inválido ou longo demais (limite de 2 minutos).');
    if (!status().installed) throw new UserError('O motor de voz não está instalado. Baixe-o em Preferências > Voz.');
    const { exe, model } = paths();
    const base = path.join(tmp, 'vesta-voice-' + crypto.randomBytes(6).toString('hex'));
    const wavFile = base + '.wav',
      txtFile = base + '.txt';
    try {
      fs.writeFileSync(wavFile, bytes);
      const args = whisperArgs({ model, wav: wavFile, lang, base });
      const run = isScript(exe) ? [process.execPath, [exe, ...args]] : [exe, args];
      const childEnvVars = childEnv(isScript(exe) ? { ELECTRON_RUN_AS_NODE: '1' } : {});
      await new Promise((resolve, reject) => {
        const child = spawnFn(run[0], run[1], {
          windowsHide: true,
          shell: false,
          env: childEnvVars,
          cwd: path.dirname(exe),
        });
        let err = '',
          done = false;
        const finish = (fn, v) => {
          if (done) return;
          done = true;
          clearTimeout(timer);
          fn(v);
        };
        const timer = setTimeout(() => {
          killFn(child);
          finish(reject, new UserError('A transcrição demorou demais e foi cancelada.'));
        }, timeoutMs);
        child.stderr?.setEncoding?.('utf8');
        child.stderr?.on('data', (b) => (err = tail(err, b, 4000)));
        child.stdout?.on('data', () => {});
        child.on('error', () => finish(reject, new UserError('Não consegui iniciar o motor de voz.')));
        child.on('close', (code) =>
          code === 0 ? finish(resolve) : finish(reject, new UserError('A transcrição falhou (código ' + code + ').'))
        );
      });
      const raw = fs.existsSync(txtFile) ? fs.readFileSync(txtFile, 'utf8') : '';
      const text = raw.replace(/\s+/g, ' ').trim();
      return { text: BLANK.test(text) ? '' : text };
    } finally {
      for (const f of [wavFile, txtFile]) fs.rmSync(f, { force: true });
    }
  }

  return { status, paths, transcribe, readState, stateFile };
}

module.exports = { createVoiceEngine, whisperArgs, MAX_SECONDS, WAV_MAX_BYTES, LANGS };
