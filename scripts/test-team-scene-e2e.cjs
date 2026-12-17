// E2E (Electron offscreen, no AI): the free scene of a team (visual v3).
//   1. the Visual dialog shows the four ready-made styles; one click applies it: the desk is a sandboxed frame from
//      vesta-scene://preset/<id> (sandbox="allow-scripts" only, no-referrer, empty allow) and the tags come up
//   2. a test scene (test/fixtures/team-scene-probe.html, a scene file of the team's own) records what it gets:
//      init with the real cast + voce, a state per member, message / arrive for a packet, pause / resume
//   3. the tags sit on the ready `seats`, the wires end on the `anchors` (and follow an `anchors` update); junk
//      messages from the scene are ignored
//   4. the scene cannot reach the network nor navigate away; it gets no window.open
//   5. a scene that never says ready -> the classic desk with a notice
//   6. the preset survives a restart; Papel theme; the scene file goes with the team
//   7. captures of each preset with a team of 2 and of 5 agents (VESTA_SCENE_SHOTS=<dir> also copies them there)
// Needs a fresh `npm run build`. Usage: node scripts/test-team-scene-e2e.cjs
const assert = require('node:assert/strict');
const fs = require('node:fs'),
  path = require('node:path');
const { _electron: electron } = require('playwright');
const scratch = require('./test-scratch.cjs');
const { mainWindow } = require('./test-windows.cjs');

const root = path.join(__dirname, '..');
const slashes = (p) => p.split(String.fromCharCode(92)).join('/');
const electronDir = slashes(path.join(root, 'electron'));
const probe = fs.readFileSync(path.join(root, 'test', 'fixtures', 'team-scene-probe.html'), 'utf8');
const PRESETS = ['manga', 'pixel', 'aquarela', 'cyberpunk'];
const data = scratch('team-scene');
const evidence = path.join(data, 'evidencias');
const shotsOut = process.env.VESTA_SCENE_SHOTS || '';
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
const member = (name, role, lead = false) => ({ name, role, lead, provider: 'claude', mode: 'read' });
const TEAMS = {
  trio: [
    member('Líder', 'planeja, distribui e junta o trabalho', true),
    member('Dev', 'implementa as tarefas'),
    member('Revisor', 'revisa o código e devolve com o motivo'),
  ],
  dupla: [member('Ana', 'coordena e testa', true), member('Bruno', 'programa as correções')],
  cinco: [
    member('Líder', 'planeja e junta o trabalho', true),
    member('Dev', 'implementa as tarefas'),
    member('Front', 'cuida da interface'),
    member('Revisor', 'revisa o código'),
    member('Docs', 'escreve a documentação'),
  ],
};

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
const launch = () =>
  electron.launch({
    executablePath: require('electron'),
    args: [root],
    env: { ...process.env, VESTA_DATA_DIR: data, VESTA_NO_UPDATE: '1', VESTA_NO_USAGE_REFRESH: '1' },
  });

(async () => {
  let app = await launch();
  let page;
  const open = async () => {
    page = await mainWindow(app);
    await page.setViewportSize({ width: 1500, height: 920 });
    await page.waitForSelector('.loading', { state: 'detached' });
  };
  await open();
  const call = (method, args) => page.evaluate(({ method, args }) => window.vesta.call(method, args), { method, args });
  const state = async () => (await call('bootstrap', {})).state;
  const teamOf = async (id) => (await state()).teams.find((t) => t.id === id);
  const inMain = (fn, arg) => app.evaluate(fn, { ...arg, dir: electronDir });
  const shot = async (name) => {
    await page.waitForTimeout(400);
    const file = path.join(evidence, name + '.png');
    await page.locator('.team-stage').screenshot({ path: file });
    if (shotsOut) fs.copyFileSync(file, path.join(shotsOut, name + '.png'));
  };
  const showTeam = async (id) => {
    await page.locator('.rail-item').filter({ hasText: 'Equipes' }).click();
    const back = page.locator('.team-back');
    if (await back.count()) await back.click();
    await page.locator('.team-tile[data-team="' + id + '"]').click();
    await page.locator('.team-view').waitFor();
  };
  const sceneFrame = async (prefix) => {
    for (let i = 0; i < 100; i++) {
      const f = page.frames().find((x) => x.url().startsWith(prefix));
      if (f) return f;
      await page.waitForTimeout(100);
    }
    throw new Error('no frame at ' + prefix);
  };
  const ready = () => page.locator('.team-stage[data-scene-ready="yes"]').waitFor({ timeout: 8000 });
  const create = async (name, members) =>
    (await call('teamCreate', { name, projectId: 'p1', goal: 'Página de contato.', members })).id;
  // The team's own scene file, as the generation (part 2) will save it.
  const ownScene = (id, html, name) =>
    inMain(
      (_, a) => {
        const ctx = process.mainModule.require(a.dir + '/main.cjs').ctx;
        const { createTeamVisual } = process.mainModule.require(a.dir + '/teams/visual.cjs');
        createTeamVisual(ctx).applyScene({ id: a.id, html: a.html, name: a.name, prompt: 'teste' });
      },
      { id, html, name }
    );
  const post = (id, list) =>
    inMain(
      (_, a) => {
        const ctx = process.mainModule.require(a.dir + '/main.cjs').ctx;
        const t = ctx.store.state.teams.find((x) => x.id === a.id);
        const at = Date.now();
        t.messages = [...(t.messages || []), ...a.list.map((m, i) => ({ id: 'm' + at + i, at: at + i, ...m }))];
        ctx.sync();
      },
      { id, list }
    );
  const setBusy = (id, memberId, busy) =>
    inMain(
      (_, a) => {
        const ctx = process.mainModule.require(a.dir + '/main.cjs').ctx;
        ctx.store.state.teams.find((x) => x.id === a.id).members.find((m) => m.id === a.memberId).busy = a.busy;
        ctx.sync();
      },
      { id, memberId, busy }
    );
  // Where the tags and the wire ends are, in the 1600x900 space of the scene.
  const overlay = () =>
    page.evaluate(() => {
      const box = document.querySelector('.team-scene').getBoundingClientRect();
      const k = 1600 / box.width;
      const tags = Object.fromEntries(
        [...document.querySelectorAll('.team-scene-tag')].map((t) => {
          const r = t.getBoundingClientRect();
          return [t.dataset.agent, { x: (r.left + r.width / 2 - box.left) * k, y: (r.top - box.top) * k }];
        })
      );
      const wires = [...document.querySelectorAll('.team-scene .team-wire')].map((w) => {
        const p = w.querySelector('.base');
        const s = p.getPointAtLength(0),
          e = p.getPointAtLength(p.getTotalLength());
        return {
          key: w.dataset.wire,
          ends: [
            [s.x * k, s.y * k],
            [e.x * k, e.y * k],
          ],
        };
      });
      return { tags, wires };
    });
  // A condition inside the scene (read through the frame; polled: a frame out of view gets no animation frames). On
  // timeout, the scene's log says what it got.
  const until = (fn, arg, opts = {}) =>
    probeFrame.waitForFunction(fn, arg, { timeout: 8000, polling: 100, ...opts }).catch(async (e) => {
      const log = await probeFrame.evaluate(() => window.__log).catch(() => []);
      throw new Error(
        e.message.split('\n')[0] +
          ' | ' +
          String(fn).slice(0, 120) +
          ' | log: ' +
          JSON.stringify(log.slice(-8)) +
          ' | pr: ' +
          log.filter((m) => /^(pause|resume)$/.test(m.type)).map((m) => m.type)
      );
    });
  const near = (a, b, tol = 3) => Math.hypot(a[0] - b[0], a[1] - b[1]) <= tol;

  let trio, probeFrame;
  try {
    trio = await create('Equipe do site', TEAMS.trio);
    const t0 = await teamOf(trio);
    const ids = [...t0.members.map((m) => m.id), 'voce'];

    await step('Visual: the four ready-made styles; a click applies one as a sandboxed scene', async () => {
      await showTeam(trio);
      assert.equal(await page.locator('.team-stage[data-art="off"]').count(), 1);
      await page.locator('[data-action="visual"]').click();
      const dialog = page.locator('.team-visual');
      await dialog.waitFor();
      assert.equal(await dialog.locator('.team-visual-preset').count(), 4);
      const thumbs = await dialog
        .locator('.team-visual-preset img')
        .evaluateAll((imgs) => Promise.all(imgs.map((i) => i.decode().then(() => i.naturalWidth))));
      assert.ok(
        thumbs.every((w) => w > 0),
        'thumbnails load: ' + thumbs
      );
      assert.equal(await dialog.locator('details[data-slot="generate"]').count(), 1, 'the slot of "Gerar com IA"');
      assert.equal(await dialog.locator('[data-action="visual-generate"]').isVisible(), false, 'collapsed');
      await page.screenshot({ path: path.join(evidence, '0-dialogo.png') });
      if (shotsOut) fs.copyFileSync(path.join(evidence, '0-dialogo.png'), path.join(shotsOut, '0-dialogo.png'));
      await dialog.locator('[data-preset="manga"]').click();
      await dialog.locator('[data-preset="manga"][aria-pressed="true"]').waitFor();
      const v = (await teamOf(trio)).visual;
      assert.deepEqual(
        { version: v.version, kind: v.kind, preset: v.preset, enabled: v.enabled },
        { version: 3, kind: 'scene', preset: 'manga', enabled: true }
      );
      assert.equal(fs.existsSync(path.join(data, 'team-scenes', trio + '.html')), false, 'a preset copies nothing');
      await page.keyboard.press('Escape');
      await ready();
      const frame = page.locator('iframe.team-scene-frame');
      assert.deepEqual(
        await frame.evaluate((f) => ({
          src: f.getAttribute('src'),
          sandbox: f.getAttribute('sandbox'),
          referrer: f.getAttribute('referrerpolicy'),
          allow: f.getAttribute('allow'),
        })),
        { src: 'vesta-scene://preset/manga', sandbox: 'allow-scripts', referrer: 'no-referrer', allow: '' }
      );
      assert.equal(await page.locator('.team-scene-tag').count(), ids.length);
      assert.equal(await page.locator('.team-card').count(), 0, 'no classic cards');
      await shot('1-manga-trio');
    });

    await step('the test scene gets init (real cast), states, message / arrive, pause / resume', async () => {
      await ownScene(trio, probe, 'Sonda');
      await page.locator('iframe.team-scene-frame[data-scene="team"]').waitFor();
      await ready();
      probeFrame = await sceneFrame('vesta-scene://team/' + trio + '?v=');
      const log = () => probeFrame.evaluate(() => window.__log);
      await until((n) => window.__log.filter((m) => m.type === 'state').length >= n, ids.length);
      const first = await log();
      assert.equal(first[0].type, 'init');
      assert.deepEqual(
        first[0].members.map((m) => m.id),
        ids
      );
      assert.equal(first[0].members[0].name, 'Líder');
      assert.equal(first[0].members[0].lead, true);
      assert.equal(first[0].members.at(-1).name, 'Você');
      assert.equal(typeof first[0].reducedMotion, 'boolean');
      for (const id of ids)
        assert.ok(
          first.some((m) => m.type === 'state' && m.id === id && m.state === 'idle'),
          'state of ' + id
        );
      await setBusy(trio, 'dev', true);
      await until(() => window.__log.some((m) => m.type === 'state' && m.id === 'dev' && m.state === 'working'));
      assert.equal(await page.locator('.team-scene-tag[data-agent="dev"]').getAttribute('data-state'), 'working');
      await page.evaluate(() => {
        window.__packets = [];
        new MutationObserver((list) => {
          for (const r of list)
            for (const n of r.addedNodes)
              if (n.classList?.contains('team-packet')) window.__packets.push(n.dataset.kind);
        }).observe(document.querySelector('.team-scene svg'), { childList: true });
      });
      await post(trio, [{ from: 'lider', to: 'dev', kind: 'task', text: 'T1: criar a página de contato' }]);
      await until(() => window.__log.some((m) => m.type === 'arrive'), null, { timeout: 8000 });
      const msgs = (await log()).filter((m) => m.type === 'message' || m.type === 'arrive');
      assert.deepEqual(msgs, [
        { type: 'message', from: 'lider', to: 'dev', kind: 'task' },
        { type: 'arrive', from: 'lider', to: 'dev', kind: 'task' },
      ]);
      const talked = (await log()).filter((m) => m.type === 'state' && m.state === 'talking').map((m) => m.id);
      assert.ok(talked.includes('lider') && talked.includes('dev'), 'sender and receiver talk: ' + talked);
      assert.deepEqual(await page.evaluate(() => window.__packets), ['task'], 'the packet ran on the overlay');
      assert.match(await page.locator('.team-scene-tag[data-agent="dev"] .team-bubble.on').innerText(), /T1/);
      await shot('2-sonda-mensagem');
      // Out of view (moved off the window) and window hidden.
      await page.evaluate(() => (document.querySelector('.team-scene').style.transform = 'translateY(-5000px)'));
      await until(() => window.__log.filter((m) => /^(pause|resume)$/.test(m.type)).at(-1)?.type === 'pause');
      await page.evaluate(() => (document.querySelector('.team-scene').style.transform = ''));
      await until(() => window.__log.filter((m) => /^(pause|resume)$/.test(m.type)).at(-1)?.type === 'resume');
      await page.evaluate(() => {
        Object.defineProperty(document, 'hidden', { configurable: true, get: () => true });
        document.dispatchEvent(new Event('visibilitychange'));
      });
      await until(() => window.__log.filter((m) => /^(pause|resume)$/.test(m.type)).at(-1)?.type === 'pause');
      await page.evaluate(() => {
        delete document.hidden;
        document.dispatchEvent(new Event('visibilitychange'));
      });
      await until(() => window.__log.filter((m) => /^(pause|resume)$/.test(m.type)).at(-1)?.type === 'resume');
      await setBusy(trio, 'dev', false);
    });

    await step('tags on the seats, wires on the anchors (and they follow an anchors update)', async () => {
      const { seats, anchors } = await probeFrame.evaluate(() => window.__ready);
      const o = await overlay();
      for (const id of ids) assert.ok(near([o.tags[id].x, o.tags[id].y], [seats[id].x, seats[id].y]), 'tag of ' + id);
      assert.ok(o.wires.length >= 3);
      for (const w of o.wires) {
        const [a, b] = w.key.split('|');
        assert.ok(near(w.ends[0], anchors[a]) || near(w.ends[0], anchors[b]), w.key + ' start');
        assert.ok(near(w.ends[1], anchors[a]) || near(w.ends[1], anchors[b]), w.key + ' end');
      }
      const moved = await probeFrame.evaluate(() => {
        const a = JSON.parse(JSON.stringify(window.__ready.anchors));
        a.dev = [800, 300];
        parent.postMessage({ type: 'anchors', anchors: { ...a, dev: [99999, 1] } }, '*'); // out of the space: ignored
        parent.postMessage({ type: 'anchors', anchors: a }, '*');
        return a;
      });
      await page.waitForTimeout(300);
      const after = await overlay();
      const wire = after.wires.find((w) => w.key.split('|').includes('dev'));
      assert.ok(
        wire.ends.some((e) => near(e, moved.dev)),
        'the wire follows dev to its new anchor'
      );
    });

    await step('the scene reaches no network, cannot navigate away and gets no popup', async () => {
      const r = await probeFrame.evaluate(async () => {
        const out = {};
        try {
          await fetch('https://example.com/');
          out.fetch = 'passou';
        } catch (e) {
          out.fetch = 'bloqueado';
        }
        out.open = window.open('https://example.com/') === null ? 'bloqueado' : 'abriu';
        try {
          top.location.href = 'https://example.com/';
          out.top = 'passou';
        } catch {
          out.top = 'bloqueado';
        }
        const img = new Image();
        out.img = await new Promise((done) => {
          img.onload = () => done('carregou');
          img.onerror = () => done('bloqueado');
          img.src = 'https://example.com/a.png';
        });
        return out;
      });
      assert.deepEqual(r, { fetch: 'bloqueado', open: 'bloqueado', top: 'bloqueado', img: 'bloqueado' });
      // Navigating the scene away: the app's frame-src refuses it (ERR_BLOCKED_BY_CSP), the main process would refuse
      // it too (will-frame-navigate), and the frame left with an error page sends the desk back to the classic look.
      await inMain(() => {
        const { BrowserWindow } = process.mainModule.require('electron');
        const wc = BrowserWindow.getAllWindows().find((w) => w.webContents.getURL().includes('index.html')).webContents;
        globalThis.__navs = [];
        wc.on('did-frame-navigate', (e, url) => globalThis.__navs.push(url));
      });
      await probeFrame.evaluate(() => (location.href = 'https://example.com/')).catch(() => {});
      await page.waitForTimeout(1200);
      const urls = page.frames().map((f) => f.url());
      const navs = await app.evaluate(() => globalThis.__navs);
      assert.ok(!navs.some((u) => u.includes('example.com')), 'nothing from the web committed: ' + navs);
      assert.ok(!urls.some((u) => u.includes('example.com')), 'no frame went to the web: ' + urls.join(', '));
      await page.locator('.team-stage[data-art="off"]').waitFor({ timeout: 5000 });
      assert.match(await page.locator('[data-art="warn"]').innerText(), /não respondeu/);
    });

    await step('a scene that never says ready falls back to the classic desk with a notice', async () => {
      await ownScene(trio, '<!doctype html><p>calada</p>', 'Calada');
      await page.locator('.team-stage[data-art="off"]').waitFor({ timeout: 9000 });
      assert.match(await page.locator('[data-art="warn"]').innerText(), /não respondeu.*clássico/);
      assert.equal(await page.locator('.team-card').count(), ids.length);
      await shot('3-sem-ready-classico');
    });

    await step('the preset survives a restart; Papel', async () => {
      await call('teamVisualPreset', { id: trio, preset: 'cyberpunk' });
      assert.equal(fs.existsSync(path.join(data, 'team-scenes', trio + '.html')), false, 'the own file went');
      await app.close();
      app = await launch();
      await open();
      await showTeam(trio);
      await ready();
      assert.equal(await page.locator('iframe.team-scene-frame').getAttribute('src'), 'vesta-scene://preset/cyberpunk');
      await call('saveSettings', { theme: 'paper' });
      await page.waitForFunction(() => document.documentElement.dataset.theme === 'paper');
      const bg = await page
        .locator('.team-scene-tag')
        .first()
        .evaluate((t) => getComputedStyle(t).backgroundColor);
      const [r, g, b] = bg
        .match(/[\d.]+/g)
        .map(Number)
        .map((n) => (bg.startsWith('color(') ? n * 255 : n));
      assert.ok(r + g + b > 500, 'the tags follow the light theme: ' + bg);
      await shot('4-cyberpunk-papel');
      await call('saveSettings', { theme: 'ink' });
      await page.waitForFunction(() => document.documentElement.dataset.theme === 'ink');
    });

    await step('captures: each preset with 2 and with 5 agents', async () => {
      for (const [label, members] of [
        ['2', TEAMS.dupla],
        ['5', TEAMS.cinco],
      ]) {
        const id = await create('Equipe de ' + label, members);
        await showTeam(id);
        for (const preset of PRESETS) {
          await call('teamVisualPreset', { id, preset });
          await page.locator('iframe.team-scene-frame[data-scene="' + preset + '"]').waitFor();
          await ready();
          assert.equal(await page.locator('.team-scene-tag').count(), members.length + 1);
          await page.waitForTimeout(900);
          await shot('cena-' + preset + '-' + label + '-agents');
        }
      }
    });

    await step('the scene file goes with the team', async () => {
      const id = await create('Equipe apagada', TEAMS.dupla);
      await ownScene(id, probe, 'Sonda');
      const file = path.join(data, 'team-scenes', id + '.html');
      assert.equal(fs.existsSync(file), true);
      await call('teamRemove', { id });
      assert.equal(fs.existsSync(file), false);
    });
  } finally {
    await app.close();
  }
  console.log('evidências: ' + (shotsOut || evidence));
  if (failed) {
    process.exitCode = 1;
    console.log(failed + ' passo(s) falharam');
  } else console.log('Cena das Equipes (visual v3) E2E: tudo certo');
})();
