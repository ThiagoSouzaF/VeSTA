// Downloads the voice engine on the person's request: the official whisper.cpp build for Windows x64 (GitHub release
// of ggml-org/whisper.cpp) and one ggml model (Hugging Face, ggerganov/whisper.cpp). Both are pinned: a fixed tag,
// URL and SHA-256 (release asset digest and the LFS hash of the model file). A file with another hash is discarded.
const fs = require('node:fs'),
  path = require('node:path'),
  crypto = require('node:crypto');
const { unzipSync } = require('fflate');
const { UserError } = require('../app/errors.cjs');

const RELEASE = 'b5907';
const ASSETS = Object.freeze({
  runtime: {
    label: 'motor whisper.cpp',
    url: 'https://github.com/ggml-org/whisper.cpp/releases/download/' + RELEASE + '/whisper-bin-x64.zip',
    sha256: 'ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b',
    size: 9168428,
  },
  models: {
    base: {
      label: 'Base',
      note: 'rápido, bom para frases curtas',
      url: 'https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin',
      sha256: '60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe',
      size: 147951465,
    },
    small: {
      label: 'Small',
      note: 'melhor em português',
      url: 'https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin',
      sha256: '1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b',
      size: 487601967,
    },
  },
});
const MODEL_IDS = Object.keys(ASSETS.models);

// Streams `url` to `file`, hashing on the way; `onProgress(done, total)` at most every 250 ms. The file only exists
// (renamed from .part) once the SHA-256 matches.
async function downloadVerified({ url, file, sha256, size, fetchFn, onProgress }) {
  if (!url.startsWith('https://')) throw new UserError('Endereço de download inválido.');
  const res = await fetchFn(url, { redirect: 'follow' });
  if (!res.ok || !res.body) throw new UserError('Falha no download (' + (res.status || 'sem resposta') + ').');
  const total = Number(res.headers?.get?.('content-length')) || size || 0;
  const part = file + '.part';
  const hash = crypto.createHash('sha256');
  const out = fs.createWriteStream(part);
  let done = 0,
    last = 0;
  try {
    for await (const chunk of res.body) {
      hash.update(chunk);
      if (!out.write(chunk)) await new Promise((r) => out.once('drain', r));
      done += chunk.length;
      if (Date.now() - last > 250) {
        last = Date.now();
        onProgress?.(done, total);
      }
    }
    await new Promise((resolve, reject) => out.end((e) => (e ? reject(e) : resolve())));
  } catch (e) {
    out.destroy();
    fs.rmSync(part, { force: true });
    throw e instanceof UserError ? e : new UserError('O download foi interrompido.');
  }
  if (hash.digest('hex') !== sha256) {
    fs.rmSync(part, { force: true });
    throw new UserError('O arquivo baixado não confere com o esperado (SHA-256). Nada foi instalado.');
  }
  onProgress?.(done, total);
  fs.renameSync(part, file);
}

// Extracts only .exe/.dll files, flat, by base name (the zip may nest them in a folder).
function unpackRuntime(zipFile, binDir) {
  const files = unzipSync(new Uint8Array(fs.readFileSync(zipFile)));
  fs.mkdirSync(binDir, { recursive: true });
  let found = false;
  for (const [name, data] of Object.entries(files)) {
    const base = path.basename(name);
    if (!/^[\w.+-]+\.(exe|dll)$/i.test(base) || !data.length) continue;
    fs.writeFileSync(path.join(binDir, base), data);
    if (base.toLowerCase() === 'whisper-cli.exe') found = true;
  }
  if (!found) throw new UserError('O pacote do motor de voz não traz o whisper-cli.exe.');
}

function createInstaller({ dir, emit = () => {}, fetchFn = globalThis.fetch, assets = ASSETS } = {}) {
  let running = null;
  const stateFile = path.join(dir, 'state.json');
  const exe = path.join(dir, 'bin', 'whisper-cli.exe');

  async function run(model) {
    const spec = assets.models[model];
    if (!spec) throw new UserError('Modelo desconhecido.');
    fs.mkdirSync(path.join(dir, 'models'), { recursive: true });
    const step = (stage) => (done, total) => emit({ type: 'voice-install', stage, done, total, model });
    try {
      if (!fs.existsSync(exe)) {
        const zip = path.join(dir, 'runtime.zip');
        await downloadVerified({ ...assets.runtime, file: zip, fetchFn, onProgress: step('runtime') });
        emit({ type: 'voice-install', stage: 'unpack', model });
        try {
          unpackRuntime(zip, path.join(dir, 'bin'));
        } finally {
          fs.rmSync(zip, { force: true });
        }
      }
      const file = path.join(dir, 'models', 'ggml-' + model + '.bin');
      if (!fs.existsSync(file)) await downloadVerified({ ...spec, file, fetchFn, onProgress: step('model') });
      fs.writeFileSync(stateFile, JSON.stringify({ model, release: RELEASE }));
      emit({ type: 'voice-install', stage: 'done', model });
    } catch (e) {
      emit({ type: 'voice-install', stage: 'error', model, message: e.userSafe ? e.message : 'A instalação falhou.' });
      throw e;
    }
  }
  // One installation at a time: a second call joins the one running.
  const install = (model) => (running ||= run(model).finally(() => (running = null)));
  return { install, busy: () => !!running };
}

module.exports = { createInstaller, downloadVerified, unpackRuntime, ASSETS, MODEL_IDS, RELEASE };
