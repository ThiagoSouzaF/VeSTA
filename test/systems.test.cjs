// Skill Systems: the library (one folder per system), where they come from (folder, GitHub pinned to a commit, a group
// found in the AIs), the detection signals and the trust a system with scripts needs.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs'),
  os = require('node:os'),
  path = require('node:path');
const { createSystemLibrary, idOf } = require('../electron/systems/library.cjs');
const src = require('../electron/systems/sources.cjs');
const { detectSystems } = require('../electron/systems/detect.cjs');
const { createSystems } = require('../electron/systems/engine.cjs');

const R = require('../electron/systems/runtime.cjs');
const { judge } = require('../electron/systems/judge.cjs');
const { removeDir } = require('../electron/util/judge-copy.cjs');

const made = [];
const tmp = () => made[made.push(fs.mkdtempSync(path.join(os.tmpdir(), 'vesta-systems-'))) - 1];
test.after(() => made.forEach(removeDir));
const skill = (name, body = '', extra = '') =>
  '---\nname: ' + name + '\ndescription: ' + name + ' faz algo' + extra + '\n---\n# ' + name + '\n' + body + '\n';
// A folder of skills: { name: body } (+ files { 'name/rel': text }).
function folder(dir, skills, files = {}) {
  for (const [name, body] of Object.entries(skills)) {
    fs.mkdirSync(path.join(dir, name), { recursive: true });
    fs.writeFileSync(path.join(dir, name, 'SKILL.md'), skill(name, body));
  }
  for (const [rel, text] of Object.entries(files)) {
    fs.mkdirSync(path.dirname(path.join(dir, rel)), { recursive: true });
    fs.writeFileSync(path.join(dir, rel), text);
  }
  return dir;
}
// A git checkout read from its files: HEAD on a branch, the commit in refs, the remote in config.
function fakeGit(dir, { remote = 'https://github.com/dono/sistema.git', commit = 'a'.repeat(40) } = {}) {
  fs.mkdirSync(path.join(dir, '.git', 'refs', 'heads'), { recursive: true });
  fs.writeFileSync(path.join(dir, '.git', 'HEAD'), 'ref: refs/heads/main\n');
  fs.writeFileSync(path.join(dir, '.git', 'refs', 'heads', 'main'), commit + '\n');
  fs.writeFileSync(path.join(dir, '.git', 'config'), '[remote "origin"]\n\turl = ' + remote + '\n');
  return dir;
}

test('library: a system keeps its skills together, apart from the library; updates keep on/off and settings', () => {
  const root = tmp();
  const lib = createSystemLibrary(root);
  const pkg = {
    name: '100x',
    origin: { kind: 'github', label: 'dono/100x', commit: 'b'.repeat(40) },
    entry: '100x',
    skills: [
      {
        name: '100x',
        text: skill('100x', 'Use /100x-judge.'),
        files: [{ path: 'references/core.md', text: 'núcleo' }],
      },
      { name: '100x-judge', text: skill('100x-judge'), files: [] },
    ],
  };
  const meta = lib.install(pkg);
  assert.equal(meta.id, '100x');
  assert.deepEqual(
    meta.skills.map((k) => [k.name, k.files]),
    [
      ['100x', 1],
      ['100x-judge', 0],
    ]
  );
  assert.equal(fs.readFileSync(path.join(lib.skillDir('100x', '100x'), 'references', 'core.md'), 'utf8'), 'núcleo');
  assert.match(lib.readSkill('100x', '100x-judge'), /name: 100x-judge/);
  assert.throws(() => lib.readSkill('100x', 'outra'), /não tem a skill/);
  assert.throws(() => lib.install(pkg), /Já existe/);
  lib.update('100x', { enabled: false });
  fs.mkdirSync(path.join(root, '100x', 'home'));
  fs.writeFileSync(path.join(root, '100x', 'home', 'config.json'), '{}');
  const again = lib.install({ ...pkg, entry: 'nenhuma' }, { replace: true });
  assert.equal(again.enabled, false, 'on/off survives an update');
  assert.equal(again.entry, '100x', 'an unknown entry falls back to the first skill');
  assert.ok(fs.existsSync(path.join(root, '100x', 'home', 'config.json')), 'the programs’ settings survive');
  assert.throws(() => lib.install({ name: 'x', skills: [] }), /ao menos uma skill/);
  assert.equal(idOf('Meu Sistema Ótimo!'), 'meu-sistema-otimo');
  lib.remove('100x');
  assert.deepEqual(lib.list(), []);
});

test('the entry and the name: the skill the others hang from, else the most cited, else the repository', () => {
  const k = (name, text = '') => ({ name, text });
  assert.equal(src.guessEntry([k('100x-judge'), k('100x'), k('100x-solo')]), '100x');
  assert.equal(
    src.guessEntry([k('revisar', 'chame /planejar'), k('planejar'), k('testar', 'depois de planejar')]),
    'planejar'
  );
  assert.equal(src.guessName([k('100x'), k('100x-judge')], '100x', '100x-engineer-skill'), '100x');
  assert.equal(src.guessName([k('a'), k('b')], 'a', 'meu-kit-skills'), 'meu-kit');
});

test('a folder: every skill below it, with the git origin and commit read from its files', () => {
  const dir = fakeGit(tmp());
  folder(path.join(dir, 'skills'), { kit: 'Use /kit-plan.', 'kit-plan': '' }, { 'kit/scripts/run.mjs': 'x' });
  const c = src.fromFolder(dir);
  assert.equal(c.name, 'kit');
  assert.equal(c.entry, 'kit');
  assert.deepEqual([c.origin.kind, c.origin.label, c.origin.commit], ['folder', 'dono/sistema', 'a'.repeat(40)]);
  assert.equal(c.tools, true, 'it brings a script');
  assert.throws(() => src.fromFolder(tmp()), /Nenhuma SKILL\.md/);
});

test('a GitHub link is read at the commit it points to now, and that commit is what gets installed', async () => {
  const sha = 'c'.repeat(40);
  const asked = [];
  const net = {
    async json(endpoint) {
      asked.push(endpoint);
      if (endpoint === 'repos/dono/kit') return { default_branch: 'main', license: { spdx_id: 'MIT' } };
      if (endpoint === 'repos/dono/kit/commits/main') return { sha };
      if (endpoint.startsWith('repos/dono/kit/git/trees/' + sha))
        return {
          tree: [
            { type: 'blob', path: 'skills/kit/SKILL.md', size: 10 },
            { type: 'blob', path: 'skills/kit/ref.md', size: 5 },
            { type: 'blob', path: 'skills/kit-plan/SKILL.md', size: 10 },
          ],
        };
      throw new Error('inesperado ' + endpoint);
    },
    async raw(owner, repo, ref, p) {
      assert.equal(ref, sha, 'every file at the pinned commit');
      return p.endsWith('SKILL.md') ? skill(p.split('/')[1]) : 'apoio';
    },
  };
  const c = await src.fromGithub('https://github.com/dono/kit', net);
  assert.deepEqual([c.origin.commit, c.origin.license, c.entry], [sha, 'MIT', 'kit']);
  assert.match(c.origin.url, new RegExp('/tree/' + sha));
  assert.deepEqual(c.skills.find((k) => k.name === 'kit').files, [{ path: 'ref.md', text: 'apoio' }]);
});

test('found in the AIs: a plugin, a linked clone, names hanging from one; single skills are not systems', () => {
  const home = tmp();
  const clone = fakeGit(path.join(home, 'clone'), { remote: 'https://github.com/x/100x-engineer-skill' });
  folder(path.join(clone, 'skills'), { '100x': 'Chame /100x-judge.', '100x-judge': '' });
  const loose = folder(path.join(home, 'claude-skills'), {
    revisar: '',
    'revisar-ui': '',
    'revisar-api': '',
    sozinha: '',
  });
  const items = [
    { provider: 'claude', name: '100x', label: '~/.claude/skills', dir: path.join(clone, 'skills', '100x') },
    { provider: 'codex', name: '100x-judge', label: '~/.codex/skills', dir: path.join(clone, 'skills', '100x-judge') },
    ...['revisar', 'revisar-ui', 'revisar-api', 'sozinha'].map((name) => ({
      provider: 'claude',
      name,
      label: '~/.claude/skills',
      dir: path.join(loose, name),
    })),
    { provider: 'claude', name: 'a', label: 'plugin kit', dir: path.join(home, 'p', 'a') },
    { provider: 'claude', name: 'b', label: 'plugin kit', dir: path.join(home, 'p', 'b') },
    { provider: 'claude', name: 'c', label: 'plugin solo', dir: path.join(home, 'q', 'c') },
  ];
  const found = detectSystems(items);
  const by = Object.fromEntries(found.map((g) => [g.name, g]));
  assert.deepEqual(Object.keys(by).sort(), ['100x', 'kit', 'revisar']);
  assert.deepEqual(by['100x'].signals.sort(), ['citações', 'git']);
  assert.deepEqual(by['100x'].providers.sort(), ['claude', 'codex'], 'the same clone in two AIs is one system');
  assert.equal(by['100x'].remote, 'https://github.com/x/100x-engineer-skill');
  assert.deepEqual(
    by.revisar.skills.map((k) => k.name),
    ['revisar', 'revisar-api', 'revisar-ui'],
    'the lone skill stays out'
  );
  assert.deepEqual(by.kit.signals, ['plugin']);
});

test('engine: install needs trust when the system brings scripts; a found group comes in whole', async () => {
  const root = tmp();
  const kit = folder(tmp(), { kit: 'Use /kit-plan.', 'kit-plan': '' }, { 'kit/run.sh': 'echo' });
  const items = ['kit', 'kit-plan'].map((name) => ({
    provider: 'claude',
    name,
    label: '~/.claude/skills',
    dir: path.join(kit, name),
  }));
  let synced = 0;
  const ctx = { sync: () => synced++, store: { state: {}, saveSoon() {} } };
  const Y = createSystems(ctx, { root, deps: { native: () => items } });
  const [g] = Y.found();
  const p = await Y.scan({ kind: 'found', key: g.key });
  assert.equal(p.tools, true);
  assert.deepEqual(
    p.skills.map((k) => [k.name, k.scripts]),
    [
      ['kit', true],
      ['kit-plan', false],
    ]
  );
  assert.throws(() => Y.install({ scanId: p.scanId }), /confia/);
  const meta = Y.install({ scanId: p.scanId, trust: true, name: 'Kit de revisão' });
  assert.deepEqual([meta.id, meta.entry, meta.tools, meta.origin.kind], ['kit-de-revisao', 'kit', true, 'native']);
  assert.ok(meta.trusted.at);
  assert.throws(() => Y.install({ scanId: p.scanId, trust: true }), /expirou/);
  assert.equal(Y.read({ id: 'kit-de-revisao' }).entryText.includes('Use /kit-plan.'), true);
  Y.set({ id: 'kit-de-revisao', entry: 'kit-plan' });
  assert.equal(Y.list()[0].entry, 'kit-plan');
  Y.remove({ id: 'kit-de-revisao' });
  assert.deepEqual(Y.list(), []);
  assert.ok(synced >= 3);
});

// A shipped system as runtime.cjs reads it: system.json and repo/ with its skills and its program.
function bundled(version = 1) {
  const dir = tmp();
  const at = path.join(dir, '100x');
  folder(
    path.join(at, 'repo', 'skills'),
    { '100x': 'Use /100x-judge.', '100x-judge': '' },
    { '100x/references/a.md': 'ref' }
  );
  fs.mkdirSync(path.join(at, 'repo', 'bin'), { recursive: true });
  fs.writeFileSync(path.join(at, 'repo', 'bin', '100x.mjs'), 'console.log(1)\n');
  const origin = { kind: 'vesta', label: 'dono/100x', commit: 'c'.repeat(40), license: 'MIT' };
  const manifest = { id: '100x', version, name: '100x Engineer', entry: '100x', adapter: '100x', tools: true, origin };
  fs.writeFileSync(path.join(at, 'system.json'), JSON.stringify(manifest));
  return dir;
}

test('shipped systems: installed once per version, never back after removed; commands and settings of their own', () => {
  const root = tmp();
  const lib = createSystemLibrary(root);
  const done = R.seedBundled(lib, {}, { dir: bundled() });
  assert.deepEqual(done, { '100x': 1 });
  const s = lib.get('100x');
  assert.deepEqual([s.entry, s.tools, s.trusted.by, s.skills.length], ['100x', true, 'vesta', 2]);
  assert.ok(fs.existsSync(path.join(root, '100x', 'skills', '100x', 'references', 'a.md')));
  assert.ok(fs.existsSync(path.join(root, '100x', 'repo', 'bin', '100x.mjs')), 'the program comes too');
  lib.update('100x', { enabled: false });
  assert.equal(R.seedBundled(lib, done, { dir: bundled() }), null, 'same version: untouched');
  assert.deepEqual(R.seedBundled(lib, done, { dir: bundled(2) }), { '100x': 2 });
  assert.equal(lib.get('100x').enabled, false, 'an update keeps it off');
  assert.equal(R.seedBundled(lib, { '100x': -1 }, { dir: bundled(3) }), null, 'removed by the person');

  const bin = R.writeShims(root, lib.list(), { exe: 'C:\\VeSTA\\VeSTA.exe' });
  const sh = fs.readFileSync(path.join(bin, '100x', '100x'), 'utf8');
  assert.match(sh, /ELECTRON_RUN_AS_NODE=1 exec "C:\/VeSTA\/VeSTA\.exe" ".+\/100x\/repo\/bin\/100x\.mjs" "\$@"/);
  assert.match(fs.readFileSync(path.join(bin, '100x', 'vesta-judge.cmd'), 'utf8'), /judge\\judge\.cjs" %\*/);
  assert.ok(fs.existsSync(path.join(bin, 'judge', 'vesta-agent.cjs')), 'the judge carries the runner files');
  const cfg = JSON.parse(fs.readFileSync(path.join(root, '100x', 'home', 'config.json'), 'utf8'));
  assert.deepEqual([cfg.review.command, cfg.watchdog.mode], ['vesta-judge', 'off']);

  const env = R.chatEnv(root, lib.get('100x'), { Path: 'C:\\Windows' }, { provider: 'codex', exe: 'codex.exe' });
  assert.equal(env.Path, path.join(root, '.bin', '100x') + path.delimiter + 'C:\\Windows', 'the same PATH key');
  assert.equal(env.PATH, undefined);
  assert.equal(env.X100_HOME, path.join(root, '100x', 'home'));
  assert.equal(JSON.parse(env.VESTA_JUDGE).provider, 'codex');
  const plain = { ...lib.get('100x'), origin: { kind: 'github' } };
  assert.deepEqual(
    R.chatEnv(root, plain, { Path: 'x' }, null),
    { Path: 'x' },
    'only what VeSTA ships runs its programs'
  );
});

test('the judge: the task points at the copy, the findings come back, the copy goes', async () => {
  const root = tmp();
  const findings = path.join(root, '.100x', 'review', 'findings.md');
  fs.mkdirSync(path.dirname(findings), { recursive: true });
  const copyDir = tmp();
  let removed = 0,
    asked;
  const env = {
    X100_ROOT: root,
    X100_FINDINGS: findings,
    X100_TASK: 'Read ' + path.join(root, '.100x', 'review', 'brief.md') + '. Write your findings to ' + findings + '.',
    VESTA_JUDGE: JSON.stringify({ provider: 'codex', model: '', exe: 'codex.exe' }),
  };
  const deps = {
    out: () => {},
    makeCopy: () => ({ dir: copyDir, remove: () => removed++ }),
    ask: async (agent, ai, prompt, opts) => {
      asked = { agent, prompt, opts };
      const f = path.join(copyDir, '.100x', 'review', 'findings.md');
      fs.mkdirSync(path.dirname(f), { recursive: true });
      fs.writeFileSync(f, '## Verdict\nReady to ship: yes\n');
      fs.writeFileSync(path.join(copyDir, '.100x', 'review', 'tela.png'), 'png');
      fs.writeFileSync(path.join(copyDir, 'app.js'), 'mexido pelo juiz');
      return { text: 'ok', error: '' };
    },
  };
  assert.equal(await judge(env, deps), 0);
  assert.deepEqual([asked.agent.mode, asked.opts.cwd], ['edit', copyDir]);
  assert.ok(!asked.prompt.includes(root + path.sep), 'every path of the task points at the copy');
  assert.match(asked.prompt, /disposable copy/);
  assert.match(fs.readFileSync(findings, 'utf8'), /Ready to ship: yes/);
  assert.ok(fs.existsSync(path.join(root, '.100x', 'review', 'tela.png')), 'its screenshots too');
  assert.equal(fs.existsSync(path.join(root, 'app.js')), false, 'nothing else comes back');
  assert.equal(removed, 1);
  assert.equal(await judge({ ...env, VESTA_JUDGE: '' }, deps), 2, 'no judge outside a VeSTA chat');
});

test('engine: the judge is another vendor when there is one; a chat gets the system only while it is on', () => {
  const root = tmp();
  const ctx = {
    integrations: { claude: { installed: true, exe: 'claude.exe' }, codex: { installed: true, exe: 'codex.exe' } },
    store: { state: {}, saveSoon() {} },
  };
  const sys = createSystems(ctx, { root, deps: { bundled: bundled(), exe: 'C:\\VeSTA.exe' } });
  sys.seed();
  assert.deepEqual(ctx.store.state.bundledSystems, { '100x': 1 });
  const opus = { provider: 'claude', model: 'claude-opus-5-5' };
  assert.equal(sys.judgeFor(opus).provider, 'codex');
  assert.equal(sys.judgeFor({ provider: 'codex' }).provider, 'claude');
  delete ctx.integrations.codex;
  const j = sys.judgeFor(opus);
  assert.deepEqual([j.provider, j.model], ['claude', 'claude-sonnet-5-5'], 'one vendor: a lighter model of it');
  const chat = { provider: 'claude', system: { id: '100x' } };
  assert.ok(sys.chatEnv(chat, { Path: '' }).X100_HOME);
  sys.set({ id: '100x', enabled: false });
  assert.equal(sys.active(chat), null);
  assert.equal(sys.chatEnv(chat, { Path: '' }).X100_HOME, undefined);
  sys.remove({ id: '100x' });
  assert.deepEqual(ctx.store.state.bundledSystems, { '100x': -1 });
  assert.equal(fs.existsSync(path.join(root, '.bin', '100x')), false);
});

test('a system in a chat: budget, the stage line, the brief once per session; off and on again', () => {
  const SY = require('../electron/shared/systems.cjs');
  assert.deepEqual(SY.normalizeBudget({ minutes: '90', tokens: -5 }), { minutes: 90, tokens: 0 });
  assert.deepEqual(SY.normalizeBudget(), SY.DEFAULT_BUDGET);
  const t0 = 1_000_000;
  const sys = { budget: { minutes: 10, tokens: 1000 }, startedAt: t0, tokens: 0 };
  assert.equal(SY.over(sys, t0 + 60000), null);
  assert.equal(SY.over(sys, t0 + 600000), 'minutes');
  assert.equal(SY.over({ ...sys, tokens: 1000 }, t0), 'tokens');
  assert.equal(SY.over({ budget: { minutes: 0, tokens: 0 }, startedAt: 1, tokens: 9e9 }, 9e12), null, '0 = no limit');
  assert.equal(SY.msLeft(sys, t0 + 60000), 540000);
  assert.equal(SY.stageOf('oi\nEtapa: Planejar\n...\n**Etapa:** Construir o núcleo\nfim'), 'Construir o núcleo');

  const root = tmp();
  const chat = { id: 'c1', provider: 'claude', messages: [] };
  const ctx = { store: { state: {}, chat: () => chat, save() {}, saveSoon() {} }, jobs: new Map() };
  const sysE = createSystems(ctx, { root, deps: { bundled: bundled(), exe: 'C:VeSTA.exe' } });
  sysE.seed();
  sysE.use({ chatId: 'c1', id: '100x', budget: { minutes: 30, tokens: 500000 } });
  assert.deepEqual(chat.system, {
    id: '100x',
    name: '100x Engineer',
    budget: { minutes: 30, tokens: 500000 },
    startedAt: 0,
    tokens: 0,
  });
  assert.equal(sysE.lib.get('100x').uses, 1);
  const text = sysE.briefFor(chat, { fresh: true });
  assert.match(text, /^<sistema nome="100x Engineer">/);
  assert.match(text, /O VeSTA é o app de desktop/);
  assert.match(text, /dono\/100x @ccccccc/);
  assert.match(text, /`100x` já está no PATH/, 'a shipped system says its commands are there');
  assert.match(text, /"Etapa: <nome curto>"/);
  assert.match(text, /até 30 min e 500 mil tokens novos/);
  assert.match(text, /<skill-de-entrada nome="100x">\n---\nname: 100x/);
  assert.equal(sysE.briefFor(chat, { fresh: false }), '', 'once per native session');
  assert.ok(sysE.briefFor(chat, { fresh: true }), 'again in a new session');
  ctx.jobs.set('c1', {});
  assert.throws(() => sysE.use({ chatId: 'c1' }), /Aguarde/);
  ctx.jobs.clear();
  sysE.use({ chatId: 'c1' });
  assert.equal(chat.system, undefined);
  sysE.set({ id: '100x', enabled: false });
  assert.throws(() => sysE.use({ chatId: 'c1', id: '100x' }), /Ligue o sistema/);
});
