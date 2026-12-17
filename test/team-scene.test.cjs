// Visual v3 das Equipes (cena livre): the check of a scene document, the saved shape, what the scene may send back
// (ready / anchors, rate), the states VeSTA sends, the scene files (store and vesta-scene:// scheme), the presets,
// the service (preset, own scene, clear, team removed) and the renderer's bridge.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs'),
  os = require('node:os'),
  path = require('node:path');
const S = require('../electron/shared/team-scene.cjs');
const scenes = require('../electron/teams/scenes.cjs');
const { createTeamVisual } = require('../electron/teams/visual.cjs');
const { teamMethods } = require('../electron/teams/methods.cjs');
const { frameAllowed } = require('../electron/app/window.cjs');

const IDS = ['lider', 'dev', 'voce'];
const tmp = () => fs.mkdtempSync(path.join(os.tmpdir(), 'vesta-scene-test-'));
const errorsOf = (html) => S.validateScene(html).errors.join(' | ');

test('validateScene: a self-contained document passes; network, <base> and meta refresh do not', () => {
  const ok =
    '<!doctype html><canvas></canvas><script>const y = 3, base = 2; if (y < base) {} parent.postMessage({}, "*")</script>';
  assert.equal(S.validateScene(ok).ok, true);
  assert.equal(S.validateScene('<img src="data:image/png;base64,AA"><a href="#x">x</a>').ok, true);
  assert.equal(S.validateScene('<svg xmlns="http://www.w3.org/2000/svg"></svg>').ok, true, 'a namespace is no load');
  assert.match(errorsOf(''), /vazia/);
  assert.match(errorsOf(null), /vazia/);
  assert.match(errorsOf('<base href="https://x.test/">'), /<base>/);
  assert.match(errorsOf('<BASE target=_top>'), /<base>/);
  assert.match(errorsOf('<meta http-equiv="refresh" content="0;url=https://x.test">'), /meta refresh/);
  for (const bad of [
    '<script src="https://x.test/a.js"></script>',
    '<img src=//x.test/a.png>',
    '<link rel=stylesheet href="http://x.test/a.css">',
    '<div style="background:url(\'https://x.test/a.png\')"></div>',
    '<style>@import "https://x.test/a.css";</style>',
    '<script>import("https://x.test/m.js")</script>',
    '<script type="module">import a from "//x.test/m.js"</script>',
  ])
    assert.match(errorsOf(bad), /rede/, bad);
  assert.match(errorsOf('<!--' + 'x'.repeat(S.MAX_BYTES) + '-->'), /1,5 MB/);
});

test('the presets: four, with name and description, each a valid scene file', () => {
  assert.deepEqual(
    S.PRESETS.map((p) => p.id),
    ['manga', 'pixel', 'aquarela', 'cyberpunk']
  );
  for (const p of S.PRESETS) {
    assert.ok(p.name && p.description, p.id);
    const html = fs.readFileSync(path.join(__dirname, '..', 'electron', 'teams', 'scenes', p.id + '.html'), 'utf8');
    assert.deepEqual(S.validateScene(html).errors, [], p.id);
    assert.ok(fs.existsSync(path.join(__dirname, '..', 'assets', 'team-scenes', p.id + '.webp')), p.id + ' thumbnail');
  }
});

test('normalizeSceneVisual and sceneUrl: preset or own file, only the contract fields', () => {
  const p = S.normalizeSceneVisual({ version: 3, kind: 'scene', preset: 'manga', createdAt: 5, extra: '<x>' });
  assert.deepEqual(p, { version: 3, kind: 'scene', preset: 'manga', name: 'Mangá', createdAt: 5, enabled: true });
  assert.equal(S.normalizeSceneVisual({ version: 3, kind: 'scene', preset: 'nope' }), null);
  assert.equal(S.normalizeSceneVisual({ version: 1, art: {} }), null);
  assert.equal(S.normalizeSceneVisual(null), null);
  const own = S.normalizeSceneVisual({ version: 3, kind: 'scene', name: 'Minha', prompt: 'p', rev: 4, enabled: false });
  assert.equal(own.rev, 4);
  assert.equal(own.enabled, false);
  assert.equal(S.ownScene(own), true);
  assert.equal(S.ownScene(p), false);
  assert.equal(S.sceneUrl('t1', p), 'vesta-scene://preset/manga');
  assert.equal(S.sceneUrl('t1', own), 'vesta-scene://team/t1?v=4');
  assert.equal(S.sceneUrl('../x', own), null, 'a strange team id has no address');
});

test('readSceneMessage: ready and anchors only with every known id, finite numbers inside 1600x900', () => {
  const seats = { lider: { x: 100, y: 500 }, dev: { x: 800, y: 600 }, voce: { x: 1400, y: 700 } };
  const anchors = { lider: [100, 400], dev: [800, 500], voce: [1400, 600] };
  assert.deepEqual(S.readSceneMessage({ type: 'ready', seats, anchors, junk: 1 }, IDS), {
    type: 'ready',
    seats,
    anchors,
  });
  assert.deepEqual(S.readSceneMessage({ type: 'anchors', anchors }, IDS), { type: 'anchors', anchors });
  const bad = [
    null,
    'ready',
    [],
    { type: 'ready', seats },
    { type: 'ready', seats: { ...seats, dev: undefined }, anchors },
    { type: 'ready', seats: { ...seats, dev: { x: 1601, y: 0 } }, anchors },
    { type: 'ready', seats: { ...seats, dev: { x: NaN, y: 0 } }, anchors },
    { type: 'ready', seats: { ...seats, dev: { x: '5', y: 0 } }, anchors },
    { type: 'ready', seats, anchors: { ...anchors, voce: [1, 901] } },
    { type: 'ready', seats, anchors: { ...anchors, voce: [1, 2, 3] } },
    { type: 'ready', seats, anchors: { ...anchors, voce: [-1, 2] } },
    { type: 'anchors', anchors: { ...anchors, voce: [Infinity, 2] } },
    { type: 'anchors', anchors: Object.fromEntries([...Array(40)].map((_, i) => ['k' + i, [1, 1]])) },
    { type: 'eval', code: 'x' },
  ];
  for (const b of bad) assert.equal(S.readSceneMessage(b, IDS), null, JSON.stringify(b));
  // Unknown extra ids are dropped, not passed on.
  const extra = S.readSceneMessage({ type: 'anchors', anchors: { ...anchors, ghost: [1, 1] } }, IDS);
  assert.deepEqual(Object.keys(extra.anchors), IDS);
});

test('rateGate: at most N per second', () => {
  let t = 0;
  const gate = S.rateGate(3, () => t);
  assert.deepEqual([gate(), gate(), gate(), gate()], [true, true, true, false]);
  t = 1001;
  assert.equal(gate(), true);
});

test('sceneState: the desk states map to idle / working / talking / waiting', () => {
  assert.equal(S.sceneState('working'), 'working');
  assert.equal(S.sceneState('waiting'), 'waiting');
  assert.equal(S.sceneState('idle'), 'idle');
  assert.equal(S.sceneState('stopped'), 'idle');
  assert.equal(S.sceneState('???'), 'idle');
  assert.equal(S.sceneState('working', true), 'talking');
  assert.equal(S.sceneKind('note'), 'answer');
  assert.equal(S.sceneKind('review'), 'review');
  const cast = S.sceneMembers({ members: [{ id: 'a', name: 'A', role: 'r', lead: true, soul: 'x', provider: 'p' }] });
  assert.deepEqual(cast, [
    { id: 'a', name: 'A', role: 'r', lead: true },
    { id: 'voce', name: 'Você', role: 'aprova e decide', lead: false },
  ]);
});

test('scene store: atomic write of a checked scene, read, remove, prune; presets by id only', () => {
  const root = path.join(tmp(), 'team-scenes');
  const store = scenes.createSceneStore({ root });
  store.write('t1', '<p>cena</p>');
  assert.equal(store.read('t1'), '<p>cena</p>');
  assert.deepEqual(fs.readdirSync(root), ['t1.html'], 'no temp file left');
  assert.throws(() => store.write('t1', '<img src="https://x.test/a.png">'), /rede/);
  assert.equal(store.read('t1'), '<p>cena</p>', 'a refused scene changes nothing');
  assert.throws(() => store.write('../fora', '<p>x</p>'), /inválido/);
  assert.equal(store.read('../fora'), null);
  store.write('t2', '<p>2</p>');
  store.prune(['t2']);
  assert.deepEqual(fs.readdirSync(root), ['t2.html']);
  store.remove('t2');
  assert.deepEqual(fs.readdirSync(root), []);
  assert.match(store.preset('pixel'), /postMessage/);
  assert.equal(store.preset('../../package'), null);
  fs.rmSync(path.dirname(root), { recursive: true, force: true });
});

test('vesta-scene:// serves presets and team files with the CSP, 404 for anything else', async () => {
  const root = tmp();
  const store = scenes.createSceneStore({ root });
  store.write('t1', '<p>minha</p>');
  let handler;
  scenes.handleScheme({ handle: (scheme, fn) => (assert.equal(scheme, 'vesta-scene'), (handler = fn)) }, () => store);
  const get = (url, method = 'GET') => handler({ url, method });
  const preset = await get('vesta-scene://preset/manga');
  assert.equal(preset.status, 200);
  const csp = preset.headers.get('content-security-policy');
  for (const part of [
    "default-src 'none'",
    "script-src 'unsafe-inline'",
    'img-src data: blob:',
    'sandbox allow-scripts',
  ])
    assert.ok(csp.includes(part), part);
  assert.ok(!/allow-same-origin|connect-src|https?:/.test(csp));
  assert.equal(preset.headers.get('x-content-type-options'), 'nosniff');
  assert.equal(await (await get('vesta-scene://team/t1?v=3')).text(), '<p>minha</p>');
  for (const url of [
    'vesta-scene://preset/nope',
    'vesta-scene://team/t2',
    'vesta-scene://team/..%2F..%2Fvesta',
    'vesta-scene://other/t1',
  ])
    assert.equal((await get(url)).status, 404, url);
  assert.equal((await get('vesta-scene://team/t1', 'POST')).status, 404);
  // A file changed on disk into something invalid is not served.
  fs.writeFileSync(path.join(root, 't1.html'), '<base href="https://x.test/">');
  assert.equal((await get('vesta-scene://team/t1')).status, 404);
  fs.rmSync(root, { recursive: true, force: true });
});

test('frames only load the app schemes', () => {
  assert.equal(frameAllowed('vesta-scene://preset/manga'), true);
  assert.equal(frameAllowed('vesta-preview://p/abc'), true);
  assert.equal(frameAllowed('about:srcdoc'), true);
  for (const u of ['https://x.test', 'http://127.0.0.1:5173/', 'file:///C:/x', 'data:text/html,x', 'javascript:1', ''])
    assert.equal(frameAllowed(u), false, u);
});

// ---- the service --------------------------------------------------------------------------------------------------
function setup() {
  const t = {
    id: 't1',
    name: 'Equipe',
    projectId: 'p1',
    members: [{ id: 'lider', name: 'Líder', role: 'r', lead: true }],
  };
  const root = tmp();
  const ctx = {
    store: { state: { teams: [t] }, save() {} },
    sync() {},
    state: () => ({ teams: [t] }),
    teamScenes: scenes.createSceneStore({ root }),
  };
  return { t, ctx, root, visual: createTeamVisual(ctx, { now: () => 1000 }) };
}

test('applyPreset saves a v3 visual at once and copies nothing; an own scene is a file; clear removes it', () => {
  const { t, ctx, root, visual } = setup();
  visual.applyPreset({ id: 't1', preset: 'aquarela' });
  assert.deepEqual(t.visual, {
    version: 3,
    kind: 'scene',
    preset: 'aquarela',
    name: 'Aquarela',
    createdAt: 1000,
    enabled: true,
  });
  assert.deepEqual(fs.readdirSync(root), []);
  assert.throws(() => visual.applyPreset({ id: 't1', preset: 'vaporwave' }), /não existe/);
  visual.applyScene({ id: 't1', html: '<p>v1</p>', name: 'Minha cena', prompt: 'p', provider: 'claude' });
  assert.equal(t.visual.rev, 1);
  assert.equal(t.visual.preset, undefined);
  assert.equal(ctx.teamScenes.read('t1'), '<p>v1</p>');
  visual.applyScene({ id: 't1', html: '<p>v2</p>', name: 'Minha cena' });
  assert.equal(t.visual.rev, 2, 'a new file, a new address');
  assert.throws(() => visual.applyScene({ id: 't1', html: '<base href=x>', name: 'x' }), /verificação/);
  assert.equal(ctx.teamScenes.read('t1'), '<p>v2</p>');
  visual.toggle({ id: 't1', enabled: false });
  assert.equal(t.visual.enabled, false);
  visual.applyPreset({ id: 't1', preset: 'pixel' });
  assert.deepEqual(fs.readdirSync(root), [], 'a preset drops the own file');
  visual.applyScene({ id: 't1', html: '<p>v3</p>', name: 'Minha cena' });
  visual.clear({ id: 't1' });
  assert.equal(t.visual, undefined);
  assert.deepEqual(fs.readdirSync(root), []);
  fs.rmSync(root, { recursive: true, force: true });
});

test('teamVisualPreset and teamRemove (the scene file goes with the team)', async () => {
  const calls = [];
  const removed = [];
  const ctx = {
    state: () => ({ ok: 1 }),
    teams: { remove: async (a) => calls.push(['remove', a.id]) },
    teamScenes: { remove: (id) => removed.push(id) },
  };
  const m = teamMethods(ctx, { visual: { applyPreset: (a) => calls.push(['preset', a.preset]) } });
  assert.deepEqual(await m.teamVisualPreset({ id: 't1', preset: 'manga' }), { ok: 1 });
  assert.deepEqual(await m.teamRemove({ id: 't1' }), { ok: 1 });
  assert.deepEqual(calls, [
    ['preset', 'manga'],
    ['remove', 't1'],
  ]);
  assert.deepEqual(removed, ['t1']);
});

// ---- renderer -----------------------------------------------------------------------------------------------------
const lib = () => import('../src/lib/teamScene.js');

test('renderer bridge: only its own frame, checked, anchors after ready and rate-limited', async () => {
  const L = await lib();
  const frame = {};
  let t = 0;
  const bridge = L.createSceneBridge({ ids: IDS, frameWindow: () => frame, gate: L.rateGate(2, () => t) });
  const seats = { lider: { x: 1, y: 1 }, dev: { x: 2, y: 2 }, voce: { x: 3, y: 3 } };
  const anchors = { lider: [1, 1], dev: [2, 2], voce: [3, 3] };
  const anchorsMsg = { source: frame, data: { type: 'anchors', anchors } };
  assert.equal(bridge(anchorsMsg), null, 'no anchors before ready');
  assert.equal(bridge({ source: {}, data: { type: 'ready', seats, anchors } }), null, 'another window');
  assert.equal(bridge({ source: null, data: { type: 'ready', seats, anchors } }), null);
  assert.equal(bridge({ source: frame, data: { type: 'ready', seats } }), null);
  assert.equal(bridge({ source: frame, data: { type: 'ready', seats, anchors } }).type, 'ready');
  assert.equal(bridge(anchorsMsg).type, 'anchors');
  assert.equal(bridge(anchorsMsg).type, 'anchors');
  assert.equal(bridge(anchorsMsg), null, 'too many in a second');
  t = 2000;
  assert.equal(bridge(anchorsMsg).type, 'anchors');
});

test('renderer: states per member (and the person), only the changes; active scene; the wire', async () => {
  const L = await lib();
  const team = { id: 't1', members: [{ id: 'lider' }, { id: 'dev' }] };
  const memberState = (_t, m) => (m.id === 'dev' ? 'working' : 'stopped');
  assert.deepEqual(L.sceneStates(team, { memberState }), { lider: 'idle', dev: 'working', voce: 'idle' });
  const next = L.sceneStates(team, { memberState, asks: 1, talking: { lider: true } });
  assert.deepEqual(next, { lider: 'talking', dev: 'working', voce: 'waiting' });
  assert.deepEqual(L.changedStates({ lider: 'idle', dev: 'working', voce: 'idle' }, next), [
    ['lider', 'talking'],
    ['voce', 'waiting'],
  ]);
  assert.equal(
    L.activeScene({ id: 't1', visual: { version: 3, kind: 'scene', preset: 'pixel' } }).url,
    'vesta-scene://preset/pixel'
  );
  assert.equal(
    L.activeScene({ id: 't1', visual: { version: 3, kind: 'scene', preset: 'pixel', enabled: false } }),
    null
  );
  assert.equal(L.activeScene({ id: 't1', visual: { art: {}, enabled: true } }), null, 'v1 art is not a scene');
  assert.match(L.sceneCurve([0, 100], [200, 100]), /^M0,100 C[-\d.]+,[-\d.]+ [-\d.]+,[-\d.]+ 200,100$/);
});
