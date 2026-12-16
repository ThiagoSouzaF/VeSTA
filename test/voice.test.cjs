// Voice input: WAV and resampling, text at the cursor, which CLIs have native voice, the whisper command, a fake
// whisper (text, timeout, cleanup) and the pinned download with its SHA-256 check against a fake network.
const { test } = require('node:test'),
  assert = require('node:assert/strict');
const fs = require('node:fs'),
  os = require('node:os'),
  path = require('node:path'),
  crypto = require('node:crypto');
const { zipSync } = require('fflate');
const { createVoiceEngine, whisperArgs } = require('../electron/voice/engine.cjs');
const { createInstaller, ASSETS } = require('../electron/voice/install.cjs');
const lib = () => import('../src/lib/voice.js');

const tmp = () => fs.mkdtempSync(path.join(os.tmpdir(), 'vesta-voice-test-'));
const sha = (b) => crypto.createHash('sha256').update(b).digest('hex');
const wavOf = async (n = 16000) => (await lib()).encodeWav(new Float32Array(n).fill(0.25));
const voiceLeftovers = () => fs.readdirSync(os.tmpdir()).filter((n) => /^vesta-voice-[0-9a-f]{12}\./.test(n));

test('WAV: PCM16 mono 16 kHz header and samples', async () => {
  const { encodeWav } = await lib();
  const wav = encodeWav(Float32Array.from([0, 1, -1, 2, -2]));
  const v = new DataView(wav.buffer);
  assert.equal(Buffer.from(wav.subarray(0, 4)).toString(), 'RIFF');
  assert.equal(Buffer.from(wav.subarray(8, 16)).toString(), 'WAVEfmt ');
  assert.equal(v.getUint16(20, true), 1, 'PCM');
  assert.equal(v.getUint16(22, true), 1, 'mono');
  assert.equal(v.getUint32(24, true), 16000);
  assert.equal(v.getUint16(34, true), 16);
  assert.equal(v.getUint32(40, true), 10);
  assert.equal(wav.length, 54);
  assert.deepEqual(
    [0, 1, 2, 3, 4].map((i) => v.getInt16(44 + i * 2, true)),
    [0, 32767, -32768, 32767, -32768]
  );
});

test('resampling: 48 kHz and 44.1 kHz to 16 kHz keep length and level; up-sampling interpolates', async () => {
  const { resample } = await lib();
  const sine = (rate, n) => Float32Array.from({ length: n }, (_, i) => Math.sin((2 * Math.PI * 200 * i) / rate));
  const a = resample(sine(48000, 48000), 48000);
  assert.equal(a.length, 16000);
  const peak = Math.max(...a);
  assert.ok(peak > 0.95 && peak <= 1, 'peak ' + peak);
  assert.equal(resample(sine(44100, 44100), 44100).length, 16000);
  assert.deepEqual([...resample(Float32Array.from([1, 1, 1]), 16000)], [1, 1, 1]);
  assert.deepEqual([...resample(Float32Array.from([0, 1]), 8000)].slice(0, 3), [0, 0.5, 1]);
  assert.equal(resample(new Float32Array(0), 48000).length, 0);
});

test('text goes at the cursor or over the selection, with spaces only where words would stick', async () => {
  const { insertAtCursor } = await lib();
  assert.deepEqual(insertAtCursor('', ' olá mundo '), { text: 'olá mundo', caret: 9 });
  assert.deepEqual(insertAtCursor('abc def', 'XY', 3), { text: 'abc XY def', caret: 6 });
  assert.deepEqual(insertAtCursor('abc def', 'XY', 4, 7), { text: 'abc XY', caret: 6 });
  assert.equal(insertAtCursor('olá', 'mundo').text, 'olá mundo');
  assert.equal(insertAtCursor('fim.', 'x', 3).text, 'fim x.');
  assert.deepEqual(insertAtCursor('abc', '   ', 1), { text: 'abc', caret: 1 }, 'empty text changes nothing');
  assert.equal(insertAtCursor('abc', 'x', 99).text, 'abc x', 'out-of-range cursor is clamped');
});

test('only Claude and Codex have a native voice mode, each with its own notice', async () => {
  const { nativeVoice, micError, formatTime } = await lib();
  assert.match(nativeVoice('claude').notice, /^No terminal, digite \/voice/);
  assert.match(nativeVoice('codex').notice, /^No terminal, digite \/voice/);
  assert.notEqual(nativeVoice('claude').notice, nativeVoice('codex').notice);
  for (const p of ['opencode', 'drael', undefined]) assert.equal(nativeVoice(p), null);
  assert.equal(micError({ name: 'NotAllowedError' }), 'O microfone não foi liberado.');
  assert.equal(formatTime(75), '1:15');
});

test('the saved language is pt unless auto was chosen', async () => {
  const { getVoiceLang, setVoiceLang } = await lib();
  const mem = new Map();
  const store = { getItem: (k) => mem.get(k) ?? null, setItem: (k, v) => mem.set(k, v) };
  assert.equal(getVoiceLang(store), 'pt');
  setVoiceLang('auto', store);
  assert.equal(getVoiceLang(store), 'auto');
  setVoiceLang('xx', store);
  assert.equal(getVoiceLang(store), 'pt');
});

test('whisper command: model, wav, language, no timestamps or progress, text file at the base', () => {
  assert.deepEqual(whisperArgs({ model: 'm.bin', wav: 'a.wav', lang: 'pt', base: 'out' }), [
    '-m',
    'm.bin',
    '-f',
    'a.wav',
    '-l',
    'pt',
    '-nt',
    '-np',
    '-otxt',
    '-of',
    'out',
  ]);
  assert.equal(whisperArgs({ model: 'm', wav: 'w', lang: 'auto', base: 'o' })[5], 'auto');
  assert.equal(
    whisperArgs({ model: 'm', wav: 'w', lang: '; rm -rf', base: 'o' })[5],
    'auto',
    'unknown language falls back'
  );
});

// A fake whisper: reads the arguments the engine builds, writes <base>.txt, and can misbehave per `mode`.
function fakeWhisper(dir, body) {
  const file = path.join(dir, 'fake-whisper.cjs');
  fs.writeFileSync(
    file,
    `const fs = require('fs'); const a = process.argv.slice(2);
     const at = (f) => a[a.indexOf(f) + 1];
     fs.writeFileSync(require('path').dirname(at('-of')) + '/args.json', JSON.stringify(a));
     ${body}`
  );
  return file;
}
const engineWith = (dir, exe, extra = {}) =>
  createVoiceEngine({ dir, env: { VESTA_VOICE_EXE: exe }, tmp: dir, ...extra });

test('transcription with a fake whisper: the text comes back and the temp files are gone', async () => {
  const dir = tmp();
  const exe = fakeWhisper(
    dir,
    `fs.writeFileSync(at('-of') + '.txt', ' Olá,\\n mundo  ');
     if (!fs.existsSync(at('-f'))) process.exit(3);`
  );
  const engine = engineWith(dir, exe);
  const { text } = await engine.transcribe({ wav: await wavOf(), lang: 'pt' });
  assert.equal(text, 'Olá, mundo');
  const args = JSON.parse(fs.readFileSync(path.join(dir, 'args.json'), 'utf8'));
  assert.equal(args[args.indexOf('-l') + 1], 'pt');
  assert.deepEqual(
    fs.readdirSync(dir).filter((n) => n.startsWith('vesta-voice-')),
    [],
    'wav and txt removed'
  );
});

test('blank audio markers become empty text; a failing whisper is an error and still cleans up', async () => {
  const dir = tmp();
  const blank = engineWith(dir, fakeWhisper(dir, `fs.writeFileSync(at('-of') + '.txt', ' [BLANK_AUDIO]\\n');`));
  assert.equal((await blank.transcribe({ wav: await wavOf() })).text, '');
  const dir2 = tmp();
  const bad = engineWith(dir2, fakeWhisper(dir2, `fs.writeFileSync(at('-of') + '.txt', 'x'); process.exit(2);`));
  await assert.rejects(bad.transcribe({ wav: await wavOf() }), /falhou/);
  assert.deepEqual(
    fs.readdirSync(dir2).filter((n) => n.startsWith('vesta-voice-')),
    []
  );
});

test('a whisper that hangs is killed by its pid after the timeout', async () => {
  const dir = tmp();
  const exe = fakeWhisper(dir, `setInterval(() => {}, 1000);`);
  const killed = [];
  const engine = engineWith(dir, exe, {
    timeoutMs: 400,
    killFn: (child) => {
      killed.push(child.pid);
      require('../electron/util/proc.cjs').kill(child);
    },
  });
  await assert.rejects(engine.transcribe({ wav: await wavOf() }), /demorou demais/);
  assert.equal(killed.length, 1);
  assert.ok(killed[0] > 0);
  assert.deepEqual(
    fs.readdirSync(dir).filter((n) => n.startsWith('vesta-voice-')),
    []
  );
});

test('bad input is refused before anything runs; the override is ignored by the packaged app', async () => {
  const dir = tmp();
  const exe = fakeWhisper(dir, `fs.writeFileSync(at('-of') + '.txt', 'x');`);
  const engine = engineWith(dir, exe);
  await assert.rejects(engine.transcribe({ wav: new Uint8Array(10) }), /inválido/);
  await assert.rejects(engine.transcribe({ wav: Buffer.from('RIFF' + 'x'.repeat(5e6)) }), /longo demais/);
  const packaged = createVoiceEngine({ dir, env: { VESTA_VOICE_EXE: exe }, isPackaged: true, tmp: dir });
  assert.equal(packaged.status().installed, false);
  await assert.rejects(packaged.transcribe({ wav: await wavOf() }), /não está instalado/);
  assert.equal(engine.status().installed, true);
});

test('the pinned downloads are https, with a full SHA-256 each', () => {
  for (const a of [ASSETS.runtime, ...Object.values(ASSETS.models)]) {
    assert.match(
      a.url,
      /^https:\/\/(github\.com\/ggml-org\/whisper\.cpp\/releases\/download\/|huggingface\.co\/ggerganov\/whisper\.cpp\/resolve\/)/
    );
    assert.match(a.sha256, /^[0-9a-f]{64}$/);
  }
  assert.deepEqual(Object.keys(ASSETS.models), ['base', 'small']);
});

// A fake network: serves the bytes of each URL; `corrupt` flips the model's content.
function fakeAssets(corrupt = false) {
  const zip = Buffer.from(
    zipSync({
      'Release/whisper-cli.exe': new Uint8Array([1, 2, 3]),
      'Release/ggml.dll': new Uint8Array([4]),
      'Release/leia.txt': new Uint8Array([5]),
    })
  );
  const model = Buffer.from('modelo-falso-'.repeat(1000));
  const assets = {
    runtime: { url: 'https://exemplo.test/runtime.zip', sha256: sha(zip), size: zip.length },
    models: { base: { label: 'Base', url: 'https://exemplo.test/base.bin', sha256: sha(model), size: model.length } },
  };
  const bodies = {
    [assets.runtime.url]: zip,
    [assets.models.base.url]: corrupt ? Buffer.concat([model, Buffer.from('!')]) : model,
  };
  const urls = [];
  const fetchFn = async (url) => {
    urls.push(url);
    const body = bodies[url];
    return body
      ? new Response(body, { status: 200, headers: { 'content-length': String(body.length) } })
      : new Response('', { status: 404 });
  };
  return { assets, fetchFn, urls };
}

test('install: downloads, checks the hash, unpacks the engine and the real engine then reports installed', async () => {
  const dir = path.join(tmp(), 'voice');
  const { assets, fetchFn, urls } = fakeAssets();
  const events = [];
  await createInstaller({ dir, assets, fetchFn, emit: (e) => events.push(e) }).install('base');
  assert.deepEqual(urls, [assets.runtime.url, assets.models.base.url]);
  assert.ok(fs.existsSync(path.join(dir, 'bin', 'whisper-cli.exe')));
  assert.ok(fs.existsSync(path.join(dir, 'bin', 'ggml.dll')));
  assert.ok(!fs.existsSync(path.join(dir, 'bin', 'leia.txt')), 'only exe/dll are extracted');
  assert.ok(!fs.existsSync(path.join(dir, 'runtime.zip')));
  assert.deepEqual(fs.readdirSync(path.join(dir, 'models')), ['ggml-base.bin']);
  assert.equal(events.at(-1).stage, 'done');
  assert.ok(
    events.some((e) => e.stage === 'model' && e.total > 0),
    'progress events carry the total'
  );
  const status = createVoiceEngine({ dir, env: {} }).status();
  assert.deepEqual(status, { installed: true, model: 'base' });
});

test('install: a file with the wrong hash is refused and nothing is left installed', async () => {
  const dir = path.join(tmp(), 'voice');
  const { assets, fetchFn } = fakeAssets(true);
  const events = [];
  await assert.rejects(
    createInstaller({ dir, assets, fetchFn, emit: (e) => events.push(e) }).install('base'),
    /SHA-256/
  );
  assert.equal(events.at(-1).stage, 'error');
  assert.deepEqual(fs.readdirSync(path.join(dir, 'models')), [], 'no model, no .part');
  assert.equal(createVoiceEngine({ dir, env: {} }).status().installed, false);
  const bad = fakeAssets();
  bad.assets.runtime.sha256 = '0'.repeat(64);
  await assert.rejects(
    createInstaller({ dir: path.join(tmp(), 'v2'), assets: bad.assets, fetchFn: bad.fetchFn }).install('base'),
    /SHA-256/
  );
  const down = createInstaller({
    dir: path.join(tmp(), 'v3'),
    assets: bad.assets,
    fetchFn: async () => new Response('', { status: 404 }),
  });
  await assert.rejects(down.install('base'), /Falha no download/);
});

test('install: an unknown model is refused', async () => {
  const { assets, fetchFn } = fakeAssets();
  await assert.rejects(createInstaller({ dir: tmp(), assets, fetchFn }).install('gigante'), /desconhecido/);
});

test('no fake whisper file is left in the temp folder by these tests', () => {
  assert.deepEqual(voiceLeftovers(), []);
});
