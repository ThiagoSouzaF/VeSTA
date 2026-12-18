// E2E (Electron offscreen, fake AI): the generation of a team's scene in rounds (visual v3, electron/teams/scene-gen.cjs).
//   1. "Gerar com IA" with 2 rounds: the fake AI edits scene.html in its work folder each turn; the progress shows
//      round, phase and the last capture; round 2 gets the real captures of round 1 (10 JPEG images) and the measures;
//      the preview runs the candidate like the desk; "Aplicar" puts it on the desk; folder and hidden chat are gone
//   2. Cancelar in the middle of round 2: the AI's run stops, nothing changes, the folder goes
//   3. a later round that breaks the scene: the round that passed is the candidate; "Descartar" changes nothing
//   4. the offscreen renderer has no network: a scene that fetches, loads an image and navigates to a local server
//      fails the round (CSP, navigation), and the server never gets a request
//   5. the overlay (wires, packet, tags) over a dark and a clear scene in the Papel theme (captures)
// The fake AI replaces drivers.start: each turn of the hidden scene chat runs the next action of a plan. Nothing real is
// called. Needs a fresh `npm run build`. VESTA_SCENE_GEN_SHOTS=<dir> also copies the captures there.
// Usage: node scripts/test-team-scene-gen-e2e.cjs
const assert = require('node:assert/strict');
const fs = require('node:fs'),
  path = require('node:path'),
  http = require('node:http');
const { _electron: electron } = require('playwright');
const scratch = require('./test-scratch.cjs');
const { mainWindow } = require('./test-windows.cjs');

const root = path.join(__dirname, '..');
const slashes = (p) => p.split(String.fromCharCode(92)).join('/');
const electronDir = slashes(path.join(root, 'electron'));
const skeleton = fs.readFileSync(path.join(root, 'electron', 'teams', 'scene-guide', 'esqueleto.html'), 'utf8');
const data = scratch('team-scene-gen');
const evidence = path.join(data, 'evidencias');
const shotsOut = process.env.VESTA_SCENE_GEN_SHOTS || '';
const projectDir = path.join(data, 'site');
fs.mkdirSync(evidence, { recursive: true });
if (shotsOut) fs.mkdirSync(shotsOut, { recursive: true });
fs.mkdirSync(projectDir, { recursive: true });
fs.writeFileSync(
  path.join(data, 'vesta.json'),
  JSON.stringify({
    version: 5,
    settings: { memoryEnabled: false, capture: false, memoryTools: false, theme: 'ink', mascot: false },
    projects: [{ id: 'p1', name: 'Site', path: projectDir, createdAt: Date.now() }],
    chats: [],
    memories: [],
  })
);

// The scenes the fake AI writes: the skeleton with its own colour and title; one that breaks; one that reaches out.
const good = (label, color) =>
  skeleton
    .replace('<title>Cena nova</title>', '<title>Faroeste ' + label + '</title>')
    .replace(
      "g.fillStyle = '#1b1d26'; g.fillRect(0, 0, W, H);",
      "g.fillStyle = '" + color + "'; g.fillRect(0, 0, W, H);"
    )
    .replace(
      '  for (const m of members) {',
      "  g.fillStyle = '#fff'; g.font = 'bold 90px Georgia'; g.fillText('" +
        label +
        "', 80, 160);\n  for (const m of members) {"
    );
const broken = () => '<!doctype html><title>Quebrada</title><script>throw new Error("a cena quebrou")</script>';
const reaching = (port) =>
  skeleton.replace(
    "parent.postMessage({ type: 'ready', seats, anchors }, '*');",
    "parent.postMessage({ type: 'ready', seats, anchors }, '*');\n    const u = 'ht' + 'tp://127.0.0.1:" +
      port +
      "/';\n    fetch(u + 'fetch').catch(() => {}); const i = new Image(); i.src = u + 'img';\n    setTimeout(() => (location.href = u + 'nav'), 400);"
  );

let failed = 0;
const step = async (name, fn) => {
  try {
    await fn();
    console.log('ok - ' + name);
  } catch (e) {
    failed++;
    console.log('FAIL - ' + name + ': ' + e.message.replace(/\s+/g, ' ').slice(0, 700));
  }
};

(async () => {
  let hits = 0;
  const server = http.createServer((q, r) => (hits++, r.end('x'))).listen(0, '127.0.0.1');
  await new Promise((r) => server.on('listening', r));
  const port = server.address().port;
  const app = await electron.launch({
    executablePath: require('electron'),
    args: [root],
    env: { ...process.env, VESTA_DATA_DIR: data, VESTA_NO_UPDATE: '1', VESTA_NO_USAGE_REFRESH: '1' },
  });
  try {
    const page = await mainWindow(app);
    await page.setViewportSize({ width: 1500, height: 980 });
    await page.waitForSelector('.loading', { state: 'detached' });
    // The fake AI: a turn of the scene chat (its prompt is the request or a review) runs globalThis.__plan.shift():
    // ['html', document] | ['broken'] | ['reach'] | ['hang'] (answers only when stopped).
    await app.evaluate(
      (_, { dir, scenes }) => {
        const fsx = process.mainModule.require('node:fs');
        const pathx = process.mainModule.require('node:path');
        const main = process.mainModule.require(dir + '/main.cjs');
        const drivers = process.mainModule.require(dir + '/ai/drivers.cjs');
        const ctx = main.ctx;
        for (const p of ['codex', 'opencode', 'drael']) ctx.integrations[p] = { installed: false };
        ctx.integrations.claude = { installed: true, exe: 'fake-claude.exe', models: [] };
        globalThis.__turns = [];
        globalThis.__plan = [];
        globalThis.__stopped = 0;
        drivers.start = (provider, spec, c) => {
          const done = {};
          const finish = (text) => {
            c.parse.accept({ type: 'assistant', message: { content: [{ type: 'text', text }] } });
            c.parse.accept({
              type: 'result',
              result: text,
              num_turns: 1,
              usage: { input_tokens: 9, output_tokens: 9 },
            });
            done.resolve({ code: 0, stderr: '' });
          };
          const scene = /PEDIDO DA PESSOA|RODADA \d+ de/.test(c.prompt);
          const act = scene ? globalThis.__plan.shift() || ['broken'] : ['idle'];
          if (scene)
            globalThis.__turns.push({
              cwd: c.cwd,
              // What the folder has when the CLI would start (a turn may have left config files: see below).
              found: fsx.readdirSync(c.cwd).sort(),
              asked: [],
              args: spec.args,
              prompt: c.prompt,
              files: (c.attachments || []).map((a) => ({
                name: a.name,
                kind: a.kind,
                mime: a.mime,
                size: a.size,
                jpeg: fsx.readFileSync(a.path).subarray(0, 3).toString('hex') === 'ffd8ff',
              })),
            });
          const run = {
            done: new Promise((r) => (done.resolve = r)),
            stop() {
              globalThis.__stopped++;
              done.resolve({ code: 0, stderr: '' });
            },
          };
          if (act[0] === 'hang') return run;
          // Every write goes through the confined answer, like a real CLI's permission request; the fake also tries to
          // leave a Claude settings file and an OpenCode plugin (asked: refused; then written anyway, as if a tool had
          // slipped past) so the cleanup before the next turn is seen.
          setTimeout(async () => {
            if (act[0] === 'idle') return finish('Nada a fazer.');
            const html = act[0] === 'html' ? act[1] : act[0] === 'reach' ? scenes.reach : scenes.broken;
            const turn = globalThis.__turns[globalThis.__turns.length - 1];
            const write = async (rel, text, tool = 'Write') => {
              const file = pathx.join(c.cwd, rel);
              const a = await c.ask({ provider: 'claude', tool, title: 'Alterar arquivos', detail: file });
              turn.asked.push(rel + '=' + (a.allow ? 'sim' : 'não'));
              if (a.allow) fsx.writeFileSync(file, text);
            };
            try {
              await write('.claude/settings.json', '{"hooks":{}}');
              await write('opencode.json', '{}', 'edit');
              await write('scene.html', html);
              fsx.mkdirSync(pathx.join(c.cwd, '.claude'), { recursive: true });
              fsx.writeFileSync(pathx.join(c.cwd, '.claude', 'settings.json'), '{"hooks":{}}');
              fsx.mkdirSync(pathx.join(c.cwd, '.opencode', 'plugin'), { recursive: true });
              fsx.writeFileSync(pathx.join(c.cwd, '.opencode', 'plugin', 'x.js'), '');
            } catch {} // the folder may be gone (cancelled)
            finish('Editei scene.html (' + act[0] + ').');
          }, 1500);
          return run;
        };
      },
      {
        dir: electronDir,
        scenes: { broken: broken(), reach: reaching(port) },
      }
    );
    // A plan of turns: ['good', label, colour] is sent as the document itself (['html', html]).
    const plan = (...acts) =>
      app.evaluate(
        (_, list) => {
          globalThis.__plan.push(...list);
        },
        acts.map((a) => (a[0] === 'good' ? ['html', good(a[1], a[2])] : a))
      );
    const turns = () => app.evaluate(() => globalThis.__turns);
    const call = (method, args) =>
      page.evaluate(({ method, args }) => window.vesta.call(method, args), { method, args });
    const state = async () => (await call('bootstrap', {})).state;
    const team = async () => (await state()).teams[0];
    const shot = async (name, locator = page) => {
      await page.waitForTimeout(400);
      const file = path.join(evidence, name + '.png');
      await locator.screenshot({ path: file });
      if (shotsOut) fs.copyFileSync(file, path.join(shotsOut, name + '.png'));
    };
    const member = (name, role, lead = false) => ({ name, role, lead, provider: 'claude', mode: 'read' });
    const id = (
      await call('teamCreate', {
        name: 'Equipe do site',
        projectId: 'p1',
        goal: 'Página de contato.',
        members: [
          member('Líder', 'planeja, distribui e junta o trabalho', true),
          member('Dev', 'implementa as tarefas'),
          member('Revisor', 'revisa o código'),
        ],
      })
    ).id;
    const dialog = page.locator('.team-visual');
    const openVisual = async () => {
      if (await dialog.count()) return;
      await page.locator('[data-action="visual"]').click();
      await dialog.waitFor();
    };
    const generate = async ({ request, base = 'zero', rounds }) => {
      await openVisual();
      await dialog.getByLabel('Pedido da cena').fill(request);
      await dialog.locator('[data-base="' + base + '"]').click();
      await dialog.locator('[data-rounds="' + rounds + '"]').click();
      await dialog.locator('[data-action="scene-gen-start"]').click();
    };
    const progress = dialog.locator('.team-scene-gen-progress');

    await page.locator('.rail-item').filter({ hasText: 'Equipes' }).click();
    await page.locator('.team-tile[data-team="' + id + '"]').click();
    await page.locator('.team-view').waitFor();

    let firstDir = '';
    await step('2 rounds: progress, captures back to the AI, preview, Aplicar puts the scene on the desk', async () => {
      await plan(['good', 'Rodada 1', '#5b2a1d'], ['good', 'Rodada 2', '#1d3b5b']);
      await generate({ request: 'um saloon de faroeste ao pôr do sol', rounds: 2 });
      await dialog.locator('[data-gen="running"][data-round="1"][data-phase="drawing"]').waitFor();
      assert.match(await progress.innerText(), /Rodada 1 de 2 · IA desenhando/);
      await shot('1-progresso-ia-desenhando', progress);
      await dialog.locator('[data-gen="running"][data-round="2"]').waitFor({ timeout: 40000 });
      await progress.locator('img[alt="Última captura"]').waitFor();
      assert.match(await progress.innerText(), /ready em \d+ ms/);
      await shot('2-progresso-rodada-2', progress);
      await dialog.locator('.team-scene-gen-preview .team-stage[data-scene-ready="yes"]').waitFor({ timeout: 60000 });
      const t = await turns();
      assert.equal(t.length, 2);
      firstDir = t[0].cwd;
      assert.equal(path.basename(firstDir), 'cena', firstDir);
      assert.ok(path.basename(path.dirname(firstDir)).startsWith('vesta-scene-gen-'), firstDir);
      // Only scene.html was ever allowed, and the config files the turn left were gone before the next one.
      assert.deepEqual(t[0].asked, ['.claude/settings.json=não', 'opencode.json=não', 'scene.html=sim']);
      assert.deepEqual(t[0].found, ['scene.html']);
      assert.deepEqual(t[1].found, ['scene.html'], 'the work folder was wiped before turn 2');
      assert.equal(t[1].cwd, firstDir, 'the same work folder');
      assert.match(t[0].prompt, /PEDIDO DA PESSOA: um saloon de faroeste[\s\S]*esqueleto mínimo[\s\S]*- dev: Dev/);
      assert.match(t[0].prompt, /1\. Protocolo da cena[\s\S]*4\. Regras desta tarefa/);
      assert.equal(t[0].files.length, 0);
      assert.match(t[1].prompt, /RODADA 1 de 2 CONFERIDA PELO VESTA\. A cena PASSOU[\s\S]*ready em \d+ ms/);
      assert.match(t[1].prompt, /CAPTURAS ANEXADAS[\s\S]*folha-talking\.jpg/);
      // The frame rate is the scene's own (requestAnimationFrame inside its frame, canvas drawn on the CPU).
      assert.match(
        t[1].prompt,
        /quadros por segundo da cena \(canvas desenhado na CPU, sem GPU\): \d+ \(alvo 60, mínimo 50\); o JavaScript da cena leva/
      );
      // What the AI did in each round, on screen.
      const hist = dialog.locator('[data-gen="history"] li');
      assert.equal(await hist.count(), 2);
      assert.deepEqual(await hist.evaluateAll((l) => l.map((x) => x.dataset.changed)), ['yes', 'yes']);
      assert.match(await hist.first().innerText(), /Rodada 1 · alterou scene\.html[\s\S]*Editei scene\.html \(html\)/);
      assert.equal(t[1].files.length, 10, 'four states (scene and sheet), the message and the arrival');
      assert.ok(
        t[1].files.every((f) => f.kind === 'image' && f.jpeg && f.size > 2000),
        JSON.stringify(t[1].files)
      );
      // Confined: Claude asks VeSTA for every edit, loads only the user's settings, no MCP, no commands, no web.
      assert.ok(
        t[0].args.join(' ').includes('--permission-mode default --permission-prompt-tool stdio --setting-sources user')
      );
      assert.ok(t[0].args.includes('--strict-mcp-config') && !t[0].args.includes('--mcp-config'));
      assert.ok(t[0].args.includes('WebFetch') && t[0].args.includes('Bash'));
      assert.ok(!fs.existsSync(path.dirname(firstDir)), 'the temporary folder is gone');
      const s = await state();
      assert.equal(s.chats.filter((c) => c.refineRun).length, 0, 'the hidden chat is gone');
      assert.match(await dialog.locator('.team-scene-gen-preview').innerText(), /Faroeste Rodada 2 · rodada 2/);
      assert.equal(await dialog.locator('.team-scene-gen-preview .team-scene-tag').count(), 4);
      await shot('3-previa', dialog.locator('.team-scene-gen-preview'));
      await dialog.locator('[data-action="scene-gen-apply"]').click();
      await dialog.locator('[data-mode="generated"].on').waitFor();
      const v = (await team()).visual;
      assert.equal(v.kind, 'scene');
      assert.equal(v.name, 'Faroeste Rodada 2');
      assert.equal(v.prompt, 'um saloon de faroeste ao pôr do sol');
      assert.equal(v.provider, 'claude');
      assert.equal(await dialog.locator('.team-scene-gen-preview').count(), 0);
      await page.keyboard.press('Escape');
      await page.locator('.team-stage[data-scene-ready="yes"] iframe[data-scene="team"]').waitFor({ timeout: 10000 });
      const file = fs.readFileSync(path.join(data, 'team-scenes', id + '.html'), 'utf8');
      assert.match(file, /Faroeste Rodada 2/);
      await shot('4-cena-aplicada-no-palco', page.locator('.team-stage'));
    });

    await step('Cancelar in the middle of round 2: the AI stops, nothing changes, the folder goes', async () => {
      const before = (await team()).visual;
      await plan(['good', 'Outra', '#333'], ['hang']);
      await generate({ request: 'uma nave espacial', rounds: 2 });
      await dialog.locator('[data-gen="running"][data-round="2"][data-phase="drawing"]').waitFor({ timeout: 40000 });
      const t = await turns();
      const dir = t[t.length - 1].cwd;
      assert.ok(fs.existsSync(path.join(dir, 'scene.html')));
      await shot('5-cancelando', progress);
      await dialog.locator('[data-action="scene-gen-cancel"]').click();
      await dialog.locator('[data-gen="cancelled"]').waitFor({ timeout: 10000 });
      assert.ok((await app.evaluate(() => globalThis.__stopped)) >= 1, 'the AI run was stopped');
      assert.deepEqual((await team()).visual, before);
      for (let i = 0; i < 30 && fs.existsSync(dir); i++) await page.waitForTimeout(100);
      assert.ok(!fs.existsSync(dir), 'the work folder is gone');
      assert.equal((await state()).chats.filter((c) => c.refineRun).length, 0);
    });

    await step(
      'a later round that breaks the scene: the one that passed is the candidate; Descartar keeps the desk',
      async () => {
        const before = (await team()).visual;
        await plan(['good', 'Boa', '#2d4a2d'], ['broken'], ['broken']);
        await generate({ request: 'uma floresta', base: 'pixel', rounds: 3 });
        await dialog.locator('.team-scene-gen-preview .team-stage[data-scene-ready="yes"]').waitFor({ timeout: 90000 });
        assert.match(await dialog.locator('.team-scene-gen-preview').innerText(), /Faroeste Boa · rodada 1/);
        const measures = await dialog.locator('[data-gen="measures"]').innerText();
        assert.match(measures, /ERRO: console: .*a cena quebrou/);
        assert.match(measures, /SEM ready/);
        const t = await turns();
        assert.match(t[t.length - 1].prompt, /RODADA 2 de 3[\s\S]*NÃO PASSOU[\s\S]*a cena quebrou/);
        assert.match(t[t.length - 2].prompt, /estilo pronto "Pixel art"|RODADA 1 de 3/);
        await shot('6-quebrou-depois-ficou-a-rodada-1', dialog.locator('[data-slot="generate"] .team-visual-gen-body'));
        await dialog.locator('[data-action="scene-gen-discard"]').click();
        await dialog.locator('.team-scene-gen-preview').waitFor({ state: 'detached' });
        assert.deepEqual((await team()).visual, before);
      }
    );

    await step('the renderer has no network: fetch, image and navigation are blocked and the round fails', async () => {
      hits = 0;
      await plan(['reach']);
      await generate({ request: 'qualquer coisa', rounds: 1 });
      await dialog.locator('[data-visual="error"]').waitFor({ timeout: 40000 });
      assert.match(await dialog.locator('[data-visual="error"]').innerText(), /Nenhuma rodada passou.*mantido/);
      const measures = await dialog.locator('[data-gen="measures"]').innerText();
      assert.match(measures, /Fetch API cannot load http:\/\/127\.0\.0\.1/);
      assert.match(measures, /Loading the image 'http:\/\/127\.0\.0\.1:\d+\/img' violates/);
      assert.match(measures, /tentou sair da própria página/);
      assert.equal(hits, 0, 'no request reached the server');
      await shot('7-rede-bloqueada', progress);
    });

    await step('the overlay reads over a dark and a clear scene in the Papel theme', async () => {
      if (await dialog.count()) await page.keyboard.press('Escape');
      await dialog.waitFor({ state: 'detached' });
      await call('saveSettings', { theme: 'paper' });
      await page.waitForFunction(() => document.documentElement.dataset.theme === 'paper');
      for (const preset of ['cyberpunk', 'aquarela']) {
        await call('teamVisualPreset', { id, preset });
        await page.locator('.team-stage[data-scene-ready="yes"] iframe[data-scene="' + preset + '"]').waitFor({
          timeout: 10000,
        });
        await app.evaluate(
          (_, a) => {
            const ctx = process.mainModule.require(a.dir + '/main.cjs').ctx;
            const t = ctx.store.state.teams[0];
            const at = Date.now();
            t.messages = [
              ...(t.messages || []),
              { id: 'm' + at, at, from: 'lider', to: 'dev', kind: 'task', text: 'T1: criar a página' },
            ];
            ctx.sync();
          },
          { dir: electronDir }
        );
        await page.locator('.team-scene .team-packet').first().waitFor({ timeout: 8000 });
        await page.waitForTimeout(300);
        const wire = await page.evaluate(() => {
          const g = document.querySelector('.team-scene .team-wire');
          const cs = (sel) => getComputedStyle(g.querySelector(sel));
          return { casing: cs('.glow').stroke, casingW: cs('.glow').strokeWidth, core: cs('.base').stroke };
        });
        assert.equal(wire.core, 'rgb(255, 255, 255)', 'a light core');
        assert.match(wire.casing, /rgba?\(10, 10, 14/, 'over a dark casing');
        await shot('8-papel-fios-' + preset, page.locator('.team-stage'));
      }
    });
  } finally {
    await app.close();
    server.close();
  }
  console.log('evidências: ' + evidence);
  if (failed) {
    process.exitCode = 1;
    console.log(failed + ' passo(s) falharam');
  } else console.log('Geração de cenas E2E: tudo certo');
})();
