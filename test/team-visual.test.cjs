// Visual das Equipes: the structural check of the AI's art, the request, the generation with a fake AI, and the renderer's
// pure side (data URL per state, state mapping, where a wire meets a sprite).
const test = require('node:test');
const assert = require('node:assert/strict');
const V = require('../electron/shared/team-visual.cjs');
const T = require('../electron/shared/teams.cjs');
const { createTeamVisual, buildPrompt, SKELETON } = require('../electron/teams/visual.cjs');
const { teamMethods } = require('../electron/teams/methods.cjs');
const fixture = require('./fixtures/team-visual-cyberpunk.json');

const IDS = ['lider', 'dev', 'revisor', 'voce'];
const clone = (x) => JSON.parse(JSON.stringify(x));
const errorsOf = (art, ids = IDS) => V.validateVisual(art, ids).errors.join(' | ');
// Puts a snippet inside the lead's sprite (before its closing tag).
const poison = (snippet) => {
  const art = clone(fixture);
  art.agents.lider.sprite = art.agents.lider.sprite.replace('</svg>', snippet + '</svg>');
  return art;
};

test('validateVisual accepts the cyberpunk fixture and returns a clean copy', () => {
  const r = V.validateVisual(fixture, IDS);
  assert.equal(r.ok, true, r.errors.join('; '));
  assert.deepEqual(Object.keys(r.art.agents).sort(), [...IDS].sort());
  assert.equal(r.art.name, 'Cyberpunk');
  assert.equal(V.validateVisual(JSON.stringify(fixture), IDS).ok, true, 'a JSON text too');
  assert.equal(
    V.validateVisual({ ...fixture, extra: '<script>' }, IDS).art.extra,
    undefined,
    'only the contract fields'
  );
  assert.equal(V.validateVisual(SKELETON, ['voce']).ok, true, 'the skeleton of the request is itself valid');
});

test('validateVisual refuses dangerous art', () => {
  assert.match(errorsOf(poison('<script>alert(1)</script>')), /script/);
  assert.match(errorsOf(poison('<foreignObject><div/></foreignObject>')), /foreignObject/);
  assert.match(errorsOf(poison('<rect onload="x()" width="1" height="1"/>')), /on\*/);
  assert.match(errorsOf(poison('<rect width="1" height="1" onclick = "x()"/>')), /on\*/);
  assert.match(errorsOf(poison('<use href="https://evil.test/a.svg#x"/>')), /href/);
  assert.match(errorsOf(poison('<use xlink:href="//evil.test/a.svg#x"/>')), /href/);
  assert.equal(V.validateVisual(poison('<use href="#x"/>'), IDS).ok, true, 'href to #id is fine');
  assert.match(errorsOf(poison('<rect fill="url(http://evil.test/x)"/>')), /url\(\)/);
  assert.match(errorsOf(poison('<rect style="fill:url(\'https://evil.test\')"/>')), /url\(\)/);
  assert.equal(V.validateVisual(poison('<rect fill="url(#g)"/>'), IDS).ok, true, 'url(#id) is fine');
  assert.match(errorsOf(poison('<style>@import "https://evil.test/a.css";</style>')), /@import/);
  assert.match(errorsOf(poison('<image href="#a" width="1" height="1"/>')), /image/);
  assert.match(errorsOf(poison('<a href="javascript:alert(1)"><rect/></a>')), /javascript|href/);
  assert.match(errorsOf(poison('<set attributeName="href" to="x"/>')), /href/);
  const bg = clone(fixture);
  bg.background = bg.background.replace('</svg>', '<script>1</script></svg>');
  assert.match(errorsOf(bg), /background.*script/);
});

test('validateVisual refuses a wrong shape', () => {
  assert.match(V.validateVisual('nope', IDS).errors[0], /JSON/);
  assert.match(V.validateVisual([], IDS).errors[0], /objeto/);
  assert.match(errorsOf({ ...fixture, version: 2 }), /version/);
  const box = clone(fixture);
  box.background = box.background.replace('viewBox="0 0 1600 900"', 'viewBox="0 0 800 600"');
  assert.match(errorsOf(box), /background: o viewBox/);
  const sprite = clone(fixture);
  sprite.agents.dev.sprite = sprite.agents.dev.sprite.replace('viewBox="0 0 160 160"', 'viewBox="0 0 100 100"');
  assert.match(errorsOf(sprite), /agents\.dev\.sprite: o viewBox/);
  const big = clone(fixture);
  big.agents.dev.sprite = big.agents.dev.sprite.replace('</svg>', '<!--' + 'x'.repeat(25 * 1024) + '--></svg>');
  assert.match(errorsOf(big), /dev\.sprite: grande demais/);
  const huge = clone(fixture);
  huge.background = huge.background.replace('</svg>', '<!--' + 'x'.repeat(81 * 1024) + '--></svg>');
  assert.match(errorsOf(huge), /background: grande demais/);
  const unknown = clone(fixture);
  unknown.agents.fantasma = unknown.agents.dev;
  assert.match(errorsOf(unknown), /fantasma.*não existe/);
  const noState = clone(fixture);
  noState.agents.dev.sprite = noState.agents.dev.sprite.replace('data-state="talking"', 'data-x="talking"');
  assert.match(errorsOf(noState), /dev\.sprite: falta o grupo <g data-state="talking">/);
  for (const bad of ['red', '#12', 'rgb(0,0,0)', 7]) {
    const c = clone(fixture);
    c.palette.wire = bad;
    assert.match(errorsOf(c), /palette\.wire/);
  }
  for (const bad of [[200, 10], [-1, 5], [10], 'x', [NaN, 1]]) {
    const a = clone(fixture);
    a.agents.dev.anchor = bad;
    assert.match(errorsOf(a), /dev\.anchor/);
  }
  assert.match(errorsOf({ ...fixture, agents: {} }), /pelo menos um/);
});

const team = () => ({
  id: 't1',
  name: 'Time do site',
  goal: 'Página de contato',
  projectId: 'p1',
  members: [
    { id: 'lider', name: 'Líder', role: 'planeja e junta o trabalho', lead: true, provider: 'claude', mode: 'read' },
    { id: 'dev', name: 'Dev', role: 'implementa as tarefas', provider: 'codex', mode: 'edit' },
    { id: 'revisor', name: 'Revisor', role: 'revisa o código', provider: 'claude', mode: 'read' },
  ],
});

test('buildPrompt carries the names, roles, contract, example and the request', () => {
  const p = buildPrompt(team(), 'gere um visual cyberpunk');
  for (const s of ['Líder', 'planeja e junta o trabalho', 'Dev', 'implementa as tarefas', 'Revisor', 'revisa o código'])
    assert.ok(p.includes(s), s);
  assert.match(p, /PEDIDO DA PESSOA: gere um visual cyberpunk/);
  assert.match(p, /- voce: Você, a pessoa/);
  assert.match(p, /ids permitidos em "agents": lider, dev, revisor, voce/);
  assert.match(p, /viewBox=\\"0 0 1600 900\\"/);
  assert.match(p, /data-state="working"/);
  assert.match(p, /SOMENTE com um JSON/);
  assert.match(p, /EXEMPLO MÍNIMO VÁLIDO/);
  assert.ok(!/RECUSADA/.test(p));
  assert.match(buildPrompt(team(), 'x', ['agents.dev.sprite: falta o grupo']), /RECUSADA[\s\S]*falta o grupo/);
});

// A fake ctx: the store, and an asker that plays the replies in order.
function setup(replies, over = {}) {
  const t = team();
  const saved = [];
  const asked = [];
  const ctx = {
    store: { state: { teams: [t] }, save: () => saved.push(1) },
    sync: () => saved.push('sync'),
    state: () => ({ teams: [t] }),
    refineAsker: {
      ask: async (opts, text) => {
        asked.push({ opts, text });
        const r = replies.shift();
        if (r instanceof Error) throw r;
        return r;
      },
    },
  };
  return { t, ctx, asked, saved, visual: createTeamVisual(ctx, { now: () => 1000, ...over }) };
}
const reply = (art) => '```json\n' + JSON.stringify(art) + '\n```';

test('generate: the AI answers well, a candidate comes back and nothing is saved yet', async () => {
  const { t, visual, asked } = setup([reply(fixture)]);
  const v = await visual.generate({ id: 't1', provider: 'claude', model: 'm', prompt: 'cyberpunk' });
  assert.equal(v.art.name, 'Cyberpunk');
  assert.equal(v.prompt, 'cyberpunk');
  assert.equal(v.createdAt, 1000);
  assert.equal(t.visual, undefined);
  assert.equal(asked.length, 1);
  assert.deepEqual(asked[0].opts, { provider: 'claude', model: 'm', projectId: 'p1', title: 'Visual da equipe' });
  await assert.rejects(visual.generate({ id: 't1', provider: 'claude', prompt: ' ' }), /pedido/);
  await assert.rejects(visual.generate({ id: 'nao', provider: 'claude', prompt: 'x' }), /Equipe não encontrada/);
});

test('generate: a refused answer gets one more try with the errors', async () => {
  const bad = poison('<script>1</script>');
  const { visual, asked } = setup(['sem JSON nenhum', reply(fixture)]);
  const v = await visual.generate({ id: 't1', provider: 'claude', prompt: 'cyberpunk' });
  assert.equal(v.art.name, 'Cyberpunk');
  assert.equal(asked.length, 2);
  assert.match(asked[1].text, /RECUSADA[\s\S]*JSON/);
  const second = setup([reply(bad), reply(fixture)]);
  await second.visual.generate({ id: 't1', provider: 'claude', prompt: 'cyberpunk' });
  assert.match(second.asked[1].text, /RECUSADA[\s\S]*script/);
});

test('generate: two refusals give a friendly error and the previous look stays', async () => {
  const bad = poison('<script>1</script>');
  const { t, visual, asked } = setup([reply(bad), reply(bad)]);
  t.visual = { enabled: true, art: fixture, prompt: 'antes' };
  await assert.rejects(
    visual.generate({ id: 't1', provider: 'claude', prompt: 'cyberpunk' }),
    /não conseguiu gerar uma arte válida.*script.*mantido/
  );
  assert.equal(asked.length, 2);
  assert.equal(t.visual.prompt, 'antes');
  // The AI itself failing is not retried and not swallowed.
  const down = setup([new Error('IA fora do ar')]);
  await assert.rejects(down.visual.generate({ id: 't1', provider: 'claude', prompt: 'x' }), /fora do ar/);
});

test('generate: one at a time per team', async () => {
  let release;
  const { ctx, visual } = setup([]);
  ctx.refineAsker.ask = () => new Promise((r) => (release = () => r(reply(fixture))));
  const first = visual.generate({ id: 't1', provider: 'claude', prompt: 'a' });
  await assert.rejects(visual.generate({ id: 't1', provider: 'claude', prompt: 'b' }), /Já tem um visual/);
  release();
  await first;
  const again = visual.generate({ id: 't1', provider: 'claude', prompt: 'c' });
  release();
  await again;
});

test('apply / toggle / clear, and the screen is not trusted with the art', async () => {
  const { t, visual, saved } = setup([reply(fixture)]);
  const cand = await visual.generate({ id: 't1', provider: 'claude', model: '', prompt: 'cyberpunk' });
  visual.apply({ id: 't1', visual: cand });
  assert.equal(t.visual.enabled, true);
  assert.equal(t.visual.art.name, 'Cyberpunk');
  assert.equal(t.visual.provider, 'claude');
  assert.ok(saved.length >= 2, 'saved and synced');
  visual.toggle({ id: 't1', enabled: false });
  assert.equal(t.visual.enabled, false);
  visual.toggle({ id: 't1', enabled: true });
  assert.equal(t.visual.enabled, true);
  assert.throws(() => visual.apply({ id: 't1', visual: { ...cand, art: poison('<script>1</script>') } }), /validação/);
  assert.equal(t.visual.art.name, 'Cyberpunk', 'a refused art changes nothing');
  assert.throws(() => visual.apply({ id: 't1', visual: { art: null } }), /validação/);
  visual.clear({ id: 't1' });
  assert.equal(t.visual, undefined);
  assert.throws(() => visual.toggle({ id: 't1', enabled: true }), /ainda não tem/);
  // A team saved with a look keeps it when edited (normalizeTeam spreads the previous one).
  const saved2 = T.normalizeTeam(
    { ...team(), name: 'Outro', members: team().members },
    { ...team(), visual: { enabled: true } }
  );
  assert.equal(saved2.visual.enabled, true);
});

test('teamMethods exposes the four visual methods over an injected service', async () => {
  const calls = [];
  const fake = Object.fromEntries(
    ['generate', 'apply', 'toggle', 'clear'].map((k) => [k, async (a) => (calls.push([k, a]), { k })])
  );
  const m = teamMethods({ state: () => ({ ok: 1 }) }, { visual: fake });
  assert.deepEqual(await m.teamVisualGenerate({ id: 'a' }), { visual: { k: 'generate' } });
  assert.deepEqual(await m.teamVisualApply({ id: 'a' }), { ok: 1 });
  assert.deepEqual(await m.teamVisualToggle({ id: 'a', enabled: true }), { ok: 1 });
  assert.deepEqual(await m.teamVisualClear({ id: 'a' }), { ok: 1 });
  assert.deepEqual(
    calls.map((c) => c[0]),
    ['generate', 'apply', 'toggle', 'clear']
  );
});

// ---- renderer side -----------------------------------------------------------------------------------------------
const lib = () => import('../src/lib/teamVisual.js');
const decode = (url) => decodeURIComponent(url.replace(/^data:image\/svg\+xml;charset=utf-8,/, ''));

test('renderer: one data URL per state, each hiding the groups of the others', async () => {
  const L = await lib();
  const urls = L.stateUrls(fixture.agents.dev.sprite.replace(' xmlns="http://www.w3.org/2000/svg"', ''));
  assert.deepEqual(Object.keys(urls), ['idle', 'working', 'talking']);
  for (const s of L.STATES) {
    assert.ok(urls[s].startsWith('data:image/svg+xml;charset=utf-8,'));
    const svg = decode(urls[s]);
    assert.match(svg, /^<svg xmlns="http:\/\/www\.w3\.org\/2000\/svg"/, 'the namespace is added when the AI forgot it');
    assert.ok(svg.includes('[data-state]:not([data-state="' + s + '"]){display:none}'));
  }
  assert.notEqual(urls.idle, urls.working);
});

test('renderer: prepareArt builds the urls, refuses bad art and scrubs CSS', async () => {
  const L = await lib();
  const ok = L.prepareArt(fixture, IDS);
  assert.equal(ok.ok, true);
  assert.ok(ok.visual.background.startsWith('data:image/svg+xml'));
  assert.deepEqual(Object.keys(ok.visual.agents).sort(), [...IDS].sort());
  assert.deepEqual(ok.visual.agents.dev.anchor, [80, 96]);
  assert.equal(ok.visual.palette.wireHot, '#00f0ff');
  const bad = L.prepareArt(poison('<script>1</script>'), IDS);
  assert.equal(bad.ok, false);
  assert.equal(bad.visual, null);
  assert.match(bad.errors.join(' '), /script/);
  assert.equal(L.prepareArt(fixture, ['lider']).ok, false, 'an agent that is not on the team');
  const cleaned = L.scrubCss(
    '<style>@import url(https://x.test/a.css); a{fill:url(https://x.test)} b{fill:url(#g)}</style>'
  );
  assert.ok(!/@import|x\.test/.test(cleaned));
  assert.ok(cleaned.includes('url(#g)'));
  const withSanitizer = L.prepareArt(fixture, IDS, () => '<svg viewBox="0 0 1 1"/>');
  assert.equal(decode(withSanitizer.visual.background).startsWith('<svg xmlns='), true, 'the sanitizer runs first');
});

test('renderer: the sprite state follows the member, talking wins', async () => {
  const L = await lib();
  assert.equal(L.spriteState('working'), 'working');
  assert.equal(L.spriteState('idle'), 'idle');
  assert.equal(L.spriteState('waiting'), 'idle');
  assert.equal(L.spriteState('stopped'), 'idle');
  assert.equal(L.spriteState('working', true), 'talking');
  assert.equal(L.spriteState('???'), 'idle');
});

test('renderer: the anchor lands on the desk; the visual is on only when saved and enabled', async () => {
  const L = await lib();
  assert.deepEqual(L.anchorPoint([500, 300], [80, 80], 160), [500, 300]);
  assert.deepEqual(L.anchorPoint([500, 300], [0, 160], 160), [420, 380]);
  assert.deepEqual(L.anchorPoint([500, 300], [160, 0], 80), [540, 260], 'a smaller sprite scales the offset');
  assert.equal(L.spriteSize(300), 96);
  assert.equal(L.spriteSize(900), 150);
  assert.equal(L.activeVisual({ visual: { art: fixture, enabled: true } }).art, fixture);
  assert.equal(L.activeVisual({ visual: { art: fixture, enabled: false } }), null);
  assert.equal(L.activeVisual({}), null);
});
