// E2E (Electron offscreen, fake AI): the generated look of a team ("Visual"), v1 art (scenery + SVG sprites); the
// scenes (v3) have their own E2E, test-team-scene-e2e.cjs.
//   1. a team from the form; "Visual" opens the dialog; an invalid answer (twice) shows the warning and keeps the classic desk
//   2. a valid answer (the fixture): preview, "Aplicar": the scenery and the sprites are <img>, the classic cards are gone
//   3. the wires meet the sprites' anchors; team messages still travel (packet, hot wire); the sprite state follows
//      the agent (working / talking)
//   4. a sprite that does not load falls back to its classic card only
//   5. Clássico / Gerado persists; Tinta and Papel captures
// The fake AI answers the "Visual" request (the hidden refine chat) from the fixture; nothing real is called.
// Needs a fresh `npm run build`. Usage: node scripts/test-team-visual-e2e.cjs
const assert = require('node:assert/strict');
const fs = require('node:fs'),
  path = require('node:path');
const { _electron: electron } = require('playwright');
const scratch = require('./test-scratch.cjs');
const { mainWindow } = require('./test-windows.cjs');

const root = path.join(__dirname, '..');
const slashes = (p) => p.split(String.fromCharCode(92)).join('/');
const electronDir = slashes(path.join(root, 'electron'));
const fixture = slashes(path.join(root, 'test', 'fixtures', 'team-visual-cyberpunk.json'));
const data = scratch('team-visual');
const evidence = path.join(data, 'evidencias');
const projectDir = path.join(data, 'site');
fs.mkdirSync(evidence, { recursive: true });
fs.mkdirSync(projectDir, { recursive: true });
fs.writeFileSync(path.join(projectDir, 'index.html'), '<h1>Site</h1>\n');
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

let failed = 0;
const step = async (name, fn) => {
  try {
    await fn();
    console.log('ok - ' + name);
  } catch (e) {
    failed++;
    console.log('FAIL - ' + name + ': ' + e.message.replace(/\s+/g, ' ').slice(0, 600));
  }
};

(async () => {
  const app = await electron.launch({
    executablePath: require('electron'),
    args: [root],
    env: { ...process.env, VESTA_DATA_DIR: data, VESTA_NO_UPDATE: '1', VESTA_NO_USAGE_REFRESH: '1' },
  });
  try {
    const page = await mainWindow(app);
    await page.setViewportSize({ width: 1500, height: 920 });
    await page.waitForSelector('.loading', { state: 'detached' });
    // The fake AI: a "Visual" request is answered from a queue ('fixture', 'bad', 'garbage'); anything else is idle chatter.
    await app.evaluate(
      (_, { dir, fixture }) => {
        const fsx = process.mainModule.require('node:fs');
        const main = process.mainModule.require(dir + '/main.cjs');
        const drivers = process.mainModule.require(dir + '/ai/drivers.cjs');
        const ctx = main.ctx;
        for (const p of ['codex', 'opencode', 'drael']) ctx.integrations[p] = { installed: false };
        ctx.integrations.claude = { installed: true, exe: 'fake-claude.exe', models: [] };
        globalThis.__asked = [];
        globalThis.__queue = [];
        const answer = (kind) => {
          if (kind === 'garbage') return 'Claro! Aqui vai um visual lindo, mas esqueci o JSON.';
          const a = JSON.parse(fsx.readFileSync(fixture, 'utf8'));
          if (kind === 'bad') a.background = a.background.replace('</svg>', '<script>alert(1)</script></svg>');
          return '```json\n' + JSON.stringify(a) + '\n```';
        };
        drivers.start = (provider, spec, c) => {
          const done = {};
          setTimeout(() => {
            let text = 'Nada a fazer.';
            if (/PEDIDO DA PESSOA/.test(c.prompt)) {
              globalThis.__asked.push(c.prompt);
              text = answer(globalThis.__queue.shift() || 'garbage');
            }
            c.parse.accept({ type: 'assistant', message: { content: [{ type: 'text', text }] } });
            c.parse.accept({
              type: 'result',
              result: text,
              num_turns: 1,
              usage: { input_tokens: 100, output_tokens: 100 },
            });
            done.resolve({ code: 0, stderr: '' });
          }, 400);
          return { done: new Promise((r) => (done.resolve = r)), stop() {} };
        };
      },
      { dir: electronDir, fixture }
    );
    const queue = (...kinds) => app.evaluate((_, k) => globalThis.__queue.push(...k), kinds);
    const state = () => page.evaluate(async () => (await window.vesta.call('bootstrap')).state);
    const team = async () => (await state()).teams[0];
    const shot = async (name) => {
      await page.waitForTimeout(500);
      await page.screenshot({ path: path.join(evidence, name + '.png') });
    };
    // Team messages as the engine would post them (the desk reads team.messages), and a member busy or not.
    const post = (list) =>
      app.evaluate(
        (_, a) => {
          const ctx = process.mainModule.require(a.dir + '/main.cjs').ctx;
          const t = ctx.store.state.teams[0];
          const at = Date.now();
          t.messages = [...(t.messages || []), ...a.list.map((m, i) => ({ id: 'm' + at + i, at: at + i, ...m }))];
          ctx.sync();
        },
        { list, dir: electronDir }
      );
    const setBusy = (member, busy) =>
      app.evaluate(
        (_, a) => {
          const ctx = process.mainModule.require(a.dir + '/main.cjs').ctx;
          ctx.store.state.teams[0].members.find((m) => m.id === a.member).busy = a.busy;
          ctx.sync();
        },
        { member, busy, dir: electronDir }
      );
    // Packets and sprite states are short-lived: a sampler in the page records every one that ever shows up.
    const watch = () =>
      page.evaluate(() => {
        window.__packets = [];
        window.__hot = 0;
        window.__sprites = {};
        const note = (el) =>
          (window.__sprites[el.getAttribute('data-agent')] ||= new Set()).add(el.getAttribute('data-sprite'));
        new MutationObserver((list) => {
          for (const r of list) {
            for (const n of r.addedNodes)
              if (n.classList?.contains('team-packet')) window.__packets.push(n.getAttribute('data-kind'));
            if (r.attributeName === 'data-sprite') note(r.target);
          }
          if (document.querySelector('.team-wire.hot')) window.__hot++;
        }).observe(document.body, {
          subtree: true,
          childList: true,
          attributes: true,
          attributeFilter: ['class', 'data-sprite'],
        });
        document.querySelectorAll('.team-sprite').forEach(note);
      });

    await step('a new team and the Visual dialog; an invalid answer keeps the classic desk', async () => {
      await page.locator('.rail-item').filter({ hasText: 'Equipes' }).click();
      await page.getByRole('button', { name: 'Montar a primeira equipe' }).click();
      await page.locator('.team-field').filter({ hasText: 'NOME' }).locator('input').fill('Equipe do site');
      await page.locator('.team-field').filter({ hasText: 'OBJETIVO' }).locator('textarea').fill('Página de contato.');
      await page.getByLabel('IA de Dev').selectOption('claude');
      await page.locator('[data-action="save"]').click();
      await page.locator('.team-view').waitFor();
      assert.equal(await page.locator('.team-card').count(), 4);
      assert.equal(await page.locator('.team-stage[data-art="off"]').count(), 1);
      await page.locator('[data-action="visual"]').click();
      const dialog = page.locator('.team-visual');
      await dialog.waitFor();
      assert.equal(await dialog.locator('[data-mode]').count(), 0, 'no Clássico/Gerado before there is a look');
      // The v1 generation waits, collapsed, in the "Gerar com IA" slot (the ready-made scenes come first).
      await dialog.locator('details[data-slot="generate"] summary').click();
      await dialog.getByLabel('Pedido do visual').fill('gere um visual cyberpunk pra minha equipe');
      await queue('bad', 'bad');
      await dialog.locator('[data-action="visual-generate"]').click();
      await dialog.locator('[data-action="visual-cancel"]').waitFor();
      await dialog.locator('[data-visual="error"]').waitFor({ timeout: 25000 });
      assert.match(await dialog.locator('[data-visual="error"]').innerText(), /não conseguiu gerar uma arte válida/);
      assert.equal(await dialog.locator('.team-art-preview').count(), 0);
      const asked = await app.evaluate(() => globalThis.__asked);
      assert.equal(asked.length, 2, 'one more try');
      assert.match(asked[1], /RECUSADA[\s\S]*script/);
      for (const s of ['Líder', 'Dev', 'Revisor', 'planeja, distribui e junta o trabalho', 'cyberpunk'])
        assert.ok(asked[0].includes(s), 'the request carries ' + s);
      assert.equal((await team()).visual, undefined, 'nothing saved');
      assert.equal((await state()).chats.filter((c) => c.refineRun).length, 0, 'the hidden chats went');
      await shot('1-recusada');
    });

    await step('a valid answer: preview, then Aplicar draws scenery and sprites as <img>', async () => {
      const dialog = page.locator('.team-visual');
      await queue('fixture');
      await dialog.locator('[data-action="visual-generate"]').click();
      await dialog.locator('.team-art-preview').waitFor({ timeout: 25000 });
      assert.equal(await dialog.locator('.team-art-preview img').count(), 5, 'scenery + 4 sprites');
      assert.equal(await dialog.locator('[data-visual="error"]').count(), 0);
      await shot('2-previa');
      await dialog.locator('[data-action="visual-apply"]').click();
      await dialog.locator('[data-mode="generated"].on').waitFor();
      const t = await team();
      assert.equal(t.visual.enabled, true);
      assert.equal(t.visual.art.name, 'Cyberpunk');
      assert.equal(t.visual.provider, 'claude');
      await page.keyboard.press('Escape');
      await dialog.waitFor({ state: 'detached' });
      await page.locator('.team-stage[data-art="on"]').waitFor();
      assert.equal(await page.locator('.team-card').count(), 0, 'the classic cards are gone');
      assert.equal(await page.locator('.team-sprite').count(), 4);
      const report = await page.evaluate(async () => {
        const imgs = [...document.querySelectorAll('.team-stage img')];
        await Promise.all(imgs.map((i) => i.decode().catch(() => {})));
        return {
          all: imgs.length,
          data: imgs.every((i) => i.src.startsWith('data:image/svg+xml')),
          loaded: imgs.filter((i) => i.complete && i.naturalWidth > 0).length,
          bg: !!document.querySelector('.team-stage > img.team-art-bg'),
          inline: [...document.querySelectorAll('.team-stage svg')].filter(
            (v) => !v.closest('button, .team-legend, .team-wires')
          ).length,
          scripts: document.querySelectorAll('.team-stage script, .team-stage foreignObject').length,
        };
      });
      assert.equal(report.all, 13, 'scenery + 4 sprites x 3 states');
      assert.ok(report.data && report.bg);
      assert.equal(report.loaded, 13, 'every image decoded');
      assert.equal(report.scripts, 0);
      assert.equal(report.inline, 0, 'no art is injected as markup (only the wires are inline SVG)');
      // The plate still carries the team's own texts; compact, the role shows on hover.
      const plate = page.locator('.team-sprite[data-agent="dev"] .team-plate');
      assert.match(await plate.innerText(), /Dev[\s\S]*Parado/);
      assert.ok(!(await plate.locator('.team-plate-role').isVisible()), 'role hidden until hover');
      await page.locator('.team-sprite[data-agent="dev"]').hover();
      assert.match(await plate.innerText(), /Dev[\s\S]*implementa as tarefas[\s\S]*Parado/);
      await page.mouse.move(5, 5);
      await shot('3-mesa-gerada-tinta');
    });

    await step('the wires meet the anchors; messages travel; the sprite state follows', async () => {
      const ends = await page.evaluate(() => {
        const stage = document.querySelector('.team-stage').getBoundingClientRect();
        const anchor = (id) => {
          const r = document.querySelector('.team-sprite[data-agent="' + id + '"]').getBoundingClientRect();
          return [r.left - stage.left + r.width * 0.5, r.top - stage.top + r.height * 0.6]; // anchor [80, 96] of 160
        };
        return [...document.querySelectorAll('.team-wire')].map((w) => {
          const [a, b] = w.getAttribute('data-wire').split('|');
          const p = w.querySelector('.base');
          const s = p.getPointAtLength(0),
            e = p.getPointAtLength(p.getTotalLength());
          const d = (u, v) => Math.hypot(u.x - v[0], u.y - v[1]);
          const [pa, pb] = [anchor(a), anchor(b)];
          return Math.min(d(s, pa) + d(e, pb), d(s, pb) + d(e, pa));
        });
      });
      assert.equal(ends.length, 3);
      for (const d of ends) assert.ok(d < 4, 'a wire ends on the anchors of its two sprites (off by ' + d + 'px)');
      await watch();
      await setBusy('dev', true);
      await page.locator('.team-sprite[data-agent="dev"][data-state="working"][data-sprite="working"]').waitFor();
      await post([
        { from: 'lider', to: 'dev', kind: 'task', text: 'T1: criar a página de contato' },
        { from: 'dev', to: 'revisor', kind: 'review', text: 'T1 pronta para revisão' },
        { from: 'lider', to: 'voce', kind: 'human', text: 'Posso juntar a branch do Dev?' },
      ]);
      await page.locator('.team-sprite[data-agent="revisor"] .team-bubble.on').waitFor({ timeout: 10000 });
      assert.match(await page.locator('.team-sprite[data-agent="revisor"] .team-bubble').innerText(), /T1 pronta/);
      await page.waitForFunction(() => window.__packets.length >= 3, null, { timeout: 15000 });
      const seen = await page.evaluate(() => ({
        kinds: window.__packets,
        hot: window.__hot,
        sprites: Object.fromEntries(Object.entries(window.__sprites).map(([k, v]) => [k, [...v]])),
      }));
      for (const k of ['task', 'review', 'human'])
        assert.ok(seen.kinds.includes(k), 'a ' + k + ' packet travelled: ' + seen.kinds);
      assert.ok(seen.hot > 0, 'a wire got hot');
      assert.ok(
        seen.sprites.dev.includes('working') && seen.sprites.dev.includes('talking'),
        'dev: ' + seen.sprites.dev
      );
      assert.ok(seen.sprites.revisor.includes('talking'), 'revisor talked: ' + seen.sprites.revisor);
      assert.ok(seen.sprites.voce.includes('talking'), 'voce got the yes request: ' + seen.sprites.voce);
      // The talking state is short: it goes back to the working one.
      await page.locator('.team-sprite[data-agent="dev"][data-sprite="working"]').waitFor({ timeout: 10000 });
      await shot('4-mensagens-nos-fios');
      await setBusy('dev', false);
      await page.locator('.team-sprite[data-agent="dev"][data-sprite="idle"]').waitFor();
    });

    await step('a sprite that does not load falls back to its classic card only', async () => {
      await page.evaluate(() => {
        for (const i of document.querySelectorAll('.team-sprite[data-agent="revisor"] img'))
          i.src = 'data:image/svg+xml,<svg';
      });
      await page.locator('.team-card[data-agent="revisor"]').waitFor();
      assert.equal(await page.locator('.team-sprite[data-agent="revisor"]').count(), 0);
      assert.equal(await page.locator('.team-sprite').count(), 3, 'the others keep their sprites');
      assert.equal(await page.locator('.team-card').count(), 1);
      assert.equal(await page.locator('.team-wire').count(), 4, 'its wires stay (Dev and Revisor talked: a new one)');
      assert.equal(await page.locator('.team-stage[data-art="on"] > img.team-art-bg').count(), 1, 'scenery stays');
      await shot('5-um-sprite-quebrado');
      // A broken scenery falls back to the current one.
      await page.evaluate(
        () => (document.querySelector('.team-stage > img.team-art-bg').src = 'data:image/svg+xml,<svg')
      );
      await page.locator('.team-stage > img.team-art-bg').waitFor({ state: 'detached' });
    });

    await step('Clássico / Gerado persists; Papel; the look can be removed', async () => {
      await page.locator('[data-action="visual"]').click();
      const dialog = page.locator('.team-visual');
      await dialog.locator('[data-mode="classic"]').click();
      await page.locator('.team-stage[data-art="off"]').waitFor();
      assert.equal(await page.locator('.team-card').count(), 4);
      assert.equal(await page.locator('.team-sprite').count(), 0);
      const t = await team();
      assert.equal(t.visual.enabled, false);
      assert.ok(t.visual.art, 'the art is kept');
      await dialog.locator('[data-mode="generated"]').click();
      await page.locator('.team-stage[data-art="on"]').waitFor();
      assert.equal(await page.locator('.team-sprite').count(), 4, 'back to generated, the broken ones tried again');
      assert.equal((await team()).visual.enabled, true);
      await page.keyboard.press('Escape');
      await page.evaluate(() => window.vesta.call('saveSettings', { theme: 'paper' }));
      await page.waitForFunction(() => document.documentElement.dataset.theme === 'paper');
      await shot('6-mesa-gerada-papel');
      await page.locator('[data-action="visual"]').click();
      await page.locator('.team-visual [data-mode="classic"]').click();
      await page.keyboard.press('Escape');
      await page.locator('.team-stage[data-art="off"]').waitFor();
      await shot('7-classica-papel');
      await page.locator('[data-action="visual"]').click();
      await page.locator('.team-visual [data-action="visual-clear"]').click();
      await page.locator('.team-visual [data-mode]').first().waitFor({ state: 'detached' });
      assert.equal((await team()).visual, undefined);
      await page.keyboard.press('Escape');
    });
  } finally {
    await app.close();
  }
  console.log('evidências: ' + evidence);
  if (failed) {
    process.exitCode = 1;
    console.log(failed + ' passo(s) falharam');
  } else console.log('Visual das Equipes E2E: tudo certo');
})();
