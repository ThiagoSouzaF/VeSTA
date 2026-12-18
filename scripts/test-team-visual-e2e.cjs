// E2E (Electron offscreen, no AI): a v1 art saved before (scenery + SVG sprites) keeps working on the desk, though it is
// no longer generated (the scenes, v3, have their own E2E: test-team-scene-e2e.cjs and test-team-scene-gen-e2e.cjs).
//   1. a team from the form; "Visual" has no v1 generation left
//   2. the saved art (the fixture): the scenery and the sprites are <img>, the classic cards are gone
//   3. the wires meet the sprites' anchors; team messages still travel (packet, hot wire); the sprite state follows
//      the agent (working / talking)
//   4. a sprite that does not load falls back to its classic card only
//   5. Clássico / Gerado persists; Tinta and Papel captures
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
    // The v1 art as it was saved before (checked like the renderer checks it).
    const seed = () =>
      app.evaluate(
        (_, { dir, fixture }) => {
          const fsx = process.mainModule.require('node:fs');
          const V = process.mainModule.require(dir + '/shared/team-visual.cjs');
          const ctx = process.mainModule.require(dir + '/main.cjs').ctx;
          const t = ctx.store.state.teams[0];
          const ids = [...t.members.map((m) => m.id), 'voce'];
          const art = V.validateVisual(JSON.parse(fsx.readFileSync(fixture, 'utf8')), ids).art;
          t.visual = { prompt: 'cyberpunk', provider: 'claude', model: '', createdAt: Date.now(), art, enabled: true };
          ctx.store.save();
          ctx.sync();
        },
        { dir: electronDir, fixture }
      );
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

    await step('a new team; the Visual dialog has no v1 generation left', async () => {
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
      assert.equal(await dialog.getByLabel('Pedido do visual').count(), 0, 'the v1 request is gone');
      assert.equal(await dialog.getByLabel('Pedido da cena').count(), 1, 'the scene generation took its place');
      await shot('1-dialogo');
    });

    await step('a v1 art saved before: scenery and sprites as <img>', async () => {
      const dialog = page.locator('.team-visual');
      await seed();
      await dialog.locator('[data-mode="generated"].on').waitFor();
      const t = await team();
      assert.equal(t.visual.enabled, true);
      assert.equal(t.visual.art.name, 'Cyberpunk');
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
      await page.locator('.team-stage[data-art="off"]').waitFor();
      await page.keyboard.press('Escape');
      await page.locator('.team-visual').waitFor({ state: 'detached' });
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
