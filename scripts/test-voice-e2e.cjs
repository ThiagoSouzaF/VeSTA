// E2E (Electron offscreen, no real AI, no real whisper): voice input in the composer.
//   1. the microphone without the engine opens the invitation (with the two models) instead of recording
//   2. with the (fake) engine installed: record, stop, the text lands at the cursor and nothing is sent
//   3. Esc cancels a recording without transcribing
//   4. "Voz nativa no terminal" shows for Claude (and calls openTerminal, a stand-in here, with the toast) and not
//      for OpenCode
//   5. Preferências > Voz shows the engine state; captures in Tinta Mangá and Papel
// The microphone is Chromium's fake device playing a WAV this script writes; VESTA_VOICE_EXE is a fake whisper (node).
// Needs a fresh `npm run build`. Usage: node scripts/test-voice-e2e.cjs
const assert = require('node:assert/strict');
const fs = require('node:fs'),
  path = require('node:path');
const { _electron: electron } = require('playwright');
const scratch = require('./test-scratch.cjs');
const { mainWindow } = require('./test-windows.cjs');

const root = path.join(__dirname, '..');
const data = scratch('voice');
const evidence = path.join(data, 'evidencias');
fs.mkdirSync(evidence, { recursive: true });

// 3 s of a 440 Hz tone, 16 kHz mono PCM16: what the fake microphone plays in a loop.
function toneWav() {
  const n = 16000 * 3,
    b = Buffer.alloc(44 + n * 2);
  b.write('RIFF', 0);
  b.writeUInt32LE(36 + n * 2, 4);
  b.write('WAVEfmt ', 8);
  b.writeUInt32LE(16, 16);
  b.writeUInt16LE(1, 20);
  b.writeUInt16LE(1, 22);
  b.writeUInt32LE(16000, 24);
  b.writeUInt32LE(32000, 28);
  b.writeUInt16LE(2, 32);
  b.writeUInt16LE(16, 34);
  b.write('data', 36);
  b.writeUInt32LE(n * 2, 40);
  for (let i = 0; i < n; i++) b.writeInt16LE(Math.round(Math.sin((2 * Math.PI * 440 * i) / 16000) * 12000), 44 + i * 2);
  return b;
}
const tone = path.join(data, 'tom.wav');
fs.writeFileSync(tone, toneWav());
// The fake whisper does not exist yet: the engine starts "not installed" and the script "installs" it later.
const fakeExe = path.join(data, 'whisper-falso.cjs');
const callsLog = path.join(data, 'whisper-chamadas.log');
const FIXED_TEXT = 'texto ditado de teste';

const now = Date.now();
const chat = (id, title, provider) => ({
  id,
  title,
  provider,
  model: '',
  projectId: null,
  mode: 'edit',
  messages: [],
  sessionId: 'sessao-' + id,
  createdAt: now,
  updatedAt: now,
  memory: false,
});
fs.writeFileSync(
  path.join(data, 'vesta.json'),
  JSON.stringify({
    version: 5,
    settings: { memoryEnabled: false, capture: false, memoryTools: false, theme: 'ink', mascot: false },
    projects: [],
    chats: [chat('cc', 'Conversa Claude', 'claude'), chat('co', 'Conversa OpenCode', 'opencode')],
    memories: [],
  })
);

let failed = 0;
const step = async (name, fn) => {
  try {
    await fn();
    console.log('ok - ' + name);
  } catch (e) {
    failed++;
    console.log('FAIL - ' + name + ': ' + e.message.replace(/\s+/g, ' ').slice(0, 500));
  }
};

(async () => {
  const app = await electron.launch({
    executablePath: require('electron'),
    args: [
      '--use-fake-ui-for-media-stream',
      '--use-fake-device-for-media-stream',
      '--use-file-for-fake-audio-capture=' + tone,
      root,
    ],
    env: {
      ...process.env,
      VESTA_DATA_DIR: data,
      VESTA_NO_UPDATE: '1',
      VESTA_NO_USAGE_REFRESH: '1',
      VESTA_VOICE_EXE: fakeExe,
    },
  });
  try {
    const page = await mainWindow(app);
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.waitForSelector('.loading', { state: 'detached' });
    const shot = (name) => page.screenshot({ path: path.join(evidence, name + '.png') });
    // openTerminal is replaced by a stand-in that records its arguments: no real terminal is opened.
    await app.evaluate(
      (_, electronDir) => {
        const main = process.mainModule.require(electronDir + '/main.cjs');
        main.ctx.integrations.claude = { installed: true, exe: 'fake-claude.exe' };
        main.ctx.integrations.opencode = { installed: true, exe: 'fake-opencode.exe' };
        globalThis.__terminals = [];
        main.methods.openTerminal = (args) => {
          globalThis.__terminals.push(args);
          return true;
        };
        globalThis.__sent = () => main.ctx.store.state.chats.reduce((n, c) => n + c.messages.length, 0);
      },
      path.join(root, 'electron').split(String.fromCharCode(92)).join('/')
    );
    const voice = page.locator('.voice');
    const mic = page.locator('.voice-button');
    const box = page.locator('textarea[aria-label="Mensagem"]');
    const state = () => voice.getAttribute('data-voice-state');
    const toast = () => page.locator('.toast').last();
    const open = (title) => page.locator('.chat-list-item').filter({ hasText: title }).click();

    await step('without the engine, the first click opens the invitation instead of recording', async () => {
      await open('Conversa Claude');
      await mic.waitFor();
      assert.equal(await state(), 'idle');
      await mic.click();
      const dialog = page.getByRole('dialog', { name: 'Ditar com a sua voz' });
      await dialog.waitFor();
      assert.equal(await state(), 'idle', 'nothing is recording');
      assert.equal(await dialog.getByRole('radio').count(), 2);
      assert.match(await dialog.innerText(), /Base[\s\S]*Small/);
      assert.ok(await dialog.getByRole('button', { name: /Baixar e instalar/ }).isVisible());
      await shot('1-convite');
      await page.mouse.click(5, 5);
      await dialog.waitFor({ state: 'detached' });
    });

    // "Installs" the engine: the fake whisper appears; it logs each call and writes the fixed text.
    fs.writeFileSync(
      fakeExe,
      `const fs = require('fs'); const a = process.argv.slice(2);
       fs.appendFileSync(${JSON.stringify(callsLog)}, a.join(' ') + '\\n');
       fs.writeFileSync(a[a.indexOf('-of') + 1] + '.txt', ${JSON.stringify(FIXED_TEXT)} + '\\n');`
    );
    const calls = () => (fs.existsSync(callsLog) ? fs.readFileSync(callsLog, 'utf8').trim().split('\n').length : 0);

    await step('record, stop: the text lands at the cursor and nothing is sent', async () => {
      await box.fill('Olá fim');
      await box.evaluate((el) => el.setSelectionRange(3, 3));
      await mic.click();
      await page.locator('.voice[data-voice-state="recording"]').waitFor();
      await page.waitForFunction(() =>
        /0:0[1-9] \/ 2:00/.test(document.querySelector('.voice-live')?.textContent || '')
      );
      await shot('2-gravando');
      await mic.click();
      await page.locator('.voice[data-voice-state="idle"]').waitFor({ timeout: 20000 });
      assert.equal(await box.inputValue(), 'Olá ' + FIXED_TEXT + ' fim');
      assert.equal(calls(), 1);
      const args = fs.readFileSync(callsLog, 'utf8');
      assert.match(args, /-l pt .*-otxt/);
      assert.equal(await app.evaluate(() => globalThis.__sent()), 0, 'nothing was sent');
      const caret = await box.evaluate((el) => el.selectionStart);
      assert.equal(caret, ('Olá ' + FIXED_TEXT).length, 'the caret is after the inserted text');
    });

    await step('Esc cancels the recording without transcribing', async () => {
      await box.fill('rascunho');
      await mic.click();
      await page.locator('.voice[data-voice-state="recording"]').waitFor();
      await page.keyboard.press('Escape');
      await page.locator('.voice[data-voice-state="idle"]').waitFor();
      await page.waitForTimeout(500);
      assert.equal(await box.inputValue(), 'rascunho');
      assert.equal(calls(), 1, 'whisper was not called again');
      assert.equal(await page.locator('.voice-live').count(), 0);
    });

    await step('"Voz nativa no terminal" for Claude calls openTerminal and tells what to type', async () => {
      await page.getByRole('button', { name: 'Mais opções de voz' }).click();
      await page.getByRole('menuitem', { name: 'Voz nativa no terminal' }).waitFor();
      await shot('3-voz-nativa');
      await page.getByRole('menuitem', { name: 'Voz nativa no terminal' }).click();
      await toast().filter({ hasText: '/voice' }).waitFor();
      assert.match(await toast().innerText(), /No terminal, digite \/voice/);
      assert.deepEqual(await app.evaluate(() => globalThis.__terminals), [{ chatId: 'cc' }]);
    });

    await step('OpenCode has no native voice: no menu', async () => {
      await open('Conversa OpenCode');
      await mic.waitFor();
      assert.equal(await page.getByRole('button', { name: 'Mais opções de voz' }).count(), 0);
    });

    await step('Preferências > Voz shows the engine and the language; Papel theme', async () => {
      await page.locator('.rail-item').filter({ hasText: 'Preferências' }).click();
      const section = page.locator('[data-section="voice"]');
      await section.waitFor();
      await section.getByText('Motor de voz instalado').waitFor();
      assert.ok(await section.getByRole('button', { name: /Remover/ }).isVisible());
      assert.equal(await section.getByLabel('Idioma da fala').inputValue(), 'pt');
      await section.scrollIntoViewIfNeeded();
      await shot('4-preferencias');
      await page.evaluate(() => window.vesta.call('saveSettings', { theme: 'paper' }));
      await page.waitForFunction(() => document.documentElement.dataset.theme === 'paper');
      await shot('5-preferencias-papel');
      await page.locator('.chat-list-item').filter({ hasText: 'Conversa Claude' }).click();
      await mic.waitFor();
      await mic.click();
      await page.locator('.voice[data-voice-state="recording"]').waitFor();
      await shot('6-gravando-papel');
      await page.keyboard.press('Escape');
    });
  } finally {
    await app.close();
  }
  console.log('evidências: ' + evidence);
  if (failed) {
    process.exitCode = 1;
    console.log(failed + ' passo(s) falharam');
  } else console.log('Voz E2E: tudo certo');
})();
