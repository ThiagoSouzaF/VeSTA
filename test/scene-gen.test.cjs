// The generation of a team's scene in rounds (electron/teams/scene-gen.cjs): the multi-turn hidden session, the
// confinement of its edits, the review texts and measures, and the loop of rounds with a fake AI and a fake renderer
// (pass, fail, cancel, the last round that passes), the drafts served by vesta-scene://draft and the work folder.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs'),
  path = require('node:path'),
  os = require('node:os');
const { createAsker } = require('../electron/refine/ask.cjs');
const { confinedAnswer } = require('../electron/ai/permissions.cjs');
const { command, CONFINED_DENIED_TOOLS } = require('../electron/ai/providers/command.cjs');
const { fileChange, changesText } = require('../electron/ai/drivers/codex.cjs');
const { patchChanges } = require('../electron/ai/drivers/opencode.cjs');
const R = require('../electron/teams/scene-review.cjs');
const G = require('../electron/teams/scene-gen.cjs');
const { createDrafts, sceneFor } = require('../electron/teams/scenes.cjs');
const S = require('../electron/shared/team-scene.cjs');
const { Store } = require('../electron/app/store.cjs');

const dirs = [];
const tmp = () => {
  const d = fs.mkdtempSync(path.join(os.tmpdir(), 'vesta-scenegen-test-'));
  dirs.push(d);
  return d;
};
const stores = [];
// The stores save late (and on exit): their pending save is dropped first, or it would bring a folder back.
test.after(() => {
  for (const st of stores) {
    clearTimeout(st.pendingSave);
    st.pendingSave = null;
  }
  dirs.forEach((d) => fs.rmSync(d, { recursive: true, force: true }));
});
const tick = () => new Promise((r) => setImmediate(r));

// ---- the hidden session of several turns ---------------------------------------------------------------------------
function askerSetup() {
  const store = new Store(tmp());
  stores.push(store);
  const staged = [],
    removed = [],
    stopped = [],
    sent = [];
  const ctx = {
    store,
    attachments: {
      stagePath: (f) => (staged.push(f), { id: 'a' + staged.length }),
      removeChat: (id) => removed.push(id),
    },
    stopChat: (id) => stopped.push(id),
  };
  let reply = (text) => 'resposta a ' + text;
  const asker = createAsker(ctx, {
    installed: () => true,
    send: async (_ctx, args) => {
      sent.push({ ...args, chat: { ...store.chat(args.chatId) } });
      if (reply === null) return; // never answers
      setImmediate(() => {
        store.chat(args.chatId).messages.push({ role: 'assistant', text: reply(args.text), status: 'done' });
        asker.onChatDone({ chatId: args.chatId, status: 'done' });
      });
    },
  });
  return { store, asker, ctx, staged, removed, stopped, sent, setReply: (f) => (reply = f) };
}

test('session: several turns in one hidden chat confined to its folder; close takes the chat and its files', async () => {
  const { store, asker, staged, removed, sent } = askerSetup();
  const s = asker.session({ provider: 'claude', model: 'm', mode: 'edit', workdir: 'C:/w', confine: true });
  assert.equal(await s.turn('um'), 'resposta a um');
  assert.equal(await s.turn('dois', { files: ['C:/w/revisao/a.jpg', 'C:/w/revisao/b.jpg'] }), 'resposta a dois');
  assert.equal(sent.length, 2);
  assert.equal(sent[0].chatId, sent[1].chatId, 'the same conversation');
  assert.equal(sent[0].attachments, undefined);
  assert.deepEqual(sent[1].attachments, ['a1', 'a2']);
  assert.deepEqual(staged, ['C:/w/revisao/a.jpg', 'C:/w/revisao/b.jpg']);
  const c = sent[0].chat;
  assert.equal(c.refineRun, true, 'out of Conversas, the phone and the memory');
  assert.equal(c.memory, false);
  assert.equal(c.skills, false);
  assert.equal(c.mode, 'edit');
  assert.equal(c.workdir, 'C:/w');
  assert.equal(c.confine, true);
  assert.equal(store.state.chats.length, 1);
  s.close();
  assert.equal(store.state.chats.length, 0);
  assert.deepEqual(removed, [s.chatId]);
  await assert.rejects(s.turn('três'), /Cancelado/);
  // ask() is one turn of a read-only session.
  assert.equal(await asker.ask({ provider: 'claude' }, 'x'), 'resposta a x');
  assert.equal(sent[2].chat.mode, 'read');
  assert.equal(sent[2].chat.confine, undefined);
  assert.equal(store.state.chats.length, 0);
});

test('session: cancel rejects the running turn at once and stops the chat; a turn has a time limit', async () => {
  const { asker, stopped, setReply } = askerSetup();
  setReply(null);
  const s = asker.session({ provider: 'claude' });
  const running = s.turn('demora');
  await tick();
  s.cancel();
  await assert.rejects(running, /Cancelado/);
  assert.deepEqual(stopped, [s.chatId]);
  assert.equal(s.cancelled(), true);
  s.close();
  const slow = asker.session({ provider: 'claude' });
  await assert.rejects(slow.turn('x', { timeoutMs: 20 }), /demorou demais/);
  slow.close();
  assert.throws(
    () => createAsker({ store: { state: { chats: [] } } }, { installed: () => false }).session({ provider: 'x' }),
    /não está instalada/
  );
});

// ---- confinement -------------------------------------------------------------------------------------------------
test('confinedAnswer: only a write to exactly <folder>/scene.html passes', () => {
  const dir = tmp();
  const file = path.join(dir, 'scene.html');
  const ok = (r) => confinedAnswer(dir, r).allow;
  assert.equal(ok({ tool: 'Edit', detail: file }), true, 'before the file exists (a new scene.html)');
  fs.writeFileSync(file, 'x');
  assert.equal(ok({ tool: 'Edit', detail: file }), true);
  assert.equal(ok({ tool: 'Write', detail: 'scene.html' }), true, 'relative to the folder');
  assert.equal(ok({ tool: 'MultiEdit', detail: dir + '/scene.html' }), true, 'forward slash');
  if (process.platform === 'win32') {
    assert.equal(ok({ tool: 'edit', detail: file.toUpperCase().replace('SCENE.HTML', 'Scene.HTML') }), true, 'case');
    const short = require('node:child_process')
      .execFileSync('cmd.exe', ['/d', '/s', '/c', '"for %I in ("' + dir + '") do @echo %~sI"'], {
        encoding: 'utf8',
        windowsVerbatimArguments: true,
      })
      .trim();
    assert.equal(ok({ tool: 'Edit', detail: path.join(short, 'scene.html') }), true, 'the folder by its 8.3 name');
  }
  const no = (detail, why) => assert.equal(ok({ tool: 'Edit', detail }), false, why + ': ' + detail);
  no(path.join(dir, '.claude', 'settings.json'), 'Claude settings (hooks, statusLine, apiKeyHelper)');
  no(path.join(dir, '.claude', 'settings.local.json'), 'Claude local settings');
  no(path.join(dir, '.mcp.json'), 'project MCP');
  no(path.join(dir, '.opencode', 'plugin', 'x.js'), 'OpenCode plugin');
  no(path.join(dir, 'opencode.json'), 'OpenCode config');
  no(path.join(dir, 'AGENTS.md'), 'instructions file');
  no(path.join(dir, 'b.html'), 'any other file');
  no(path.join(dir, 'sub', 'scene.html'), 'scene.html in a subfolder');
  no(path.join(dir, 'scene.html') + ', ' + path.join(dir, 'b.html'), 'one good and one bad');
  no(path.join(dir, '..', 'scene.html'), '..');
  no(dir + path.sep + 'x' + path.sep + '..' + path.sep + 'scene.html', '.. even when it comes back');
  no(dir + '\\..\\' + path.basename(dir) + '\\scene.html', '.. with backslashes');
  no(path.join(dir + '-irma', 'scene.html'), 'a sibling with the prefix');
  no('\\\\localhost\\c$\\' + file.slice(3), 'UNC');
  no('\\\\?\\' + file, 'device path');
  no('//localhost/c$/' + file.slice(3).replaceAll('\\', '/'), 'UNC with slashes');
  no(file + ':x', 'alternate data stream');
  no(file + '::$DATA', 'default data stream');
  no(file + '.', 'trailing dot');
  no(file + ' ', 'trailing space');
  no(path.join(dir, 'SCENE~1.HTM'), '8.3 alias of the file');
  no('C:scene.html', 'drive-relative');
  no('', 'nothing');
  no(dir, 'the folder itself (Codex grantRoot)');
  for (const t of ['Bash', 'command', 'WebFetch', 'permissions', 'mcp', 'Read', 'mcp__memory__write'])
    assert.equal(ok({ tool: t, detail: file, command: 'dir' }), false, t);
  assert.match(confinedAnswer(dir, { tool: 'Bash' }).message, /só dá para editar o arquivo scene.html/);
});

test('confinedAnswer: a link, junction or hard link named scene.html is refused', () => {
  const dir = tmp(),
    out = tmp();
  const target = path.join(out, 'alvo.html');
  fs.writeFileSync(target, 'x');
  const file = path.join(dir, 'scene.html');
  fs.linkSync(target, file);
  assert.equal(confinedAnswer(dir, { tool: 'Edit', detail: file }).allow, false, 'hard link');
  fs.rmSync(file);
  try {
    fs.symlinkSync(target, file, 'file');
    assert.equal(confinedAnswer(dir, { tool: 'Edit', detail: file }).allow, false, 'symbolic link');
    fs.rmSync(file);
  } catch (e) {
    if (e.code !== 'EPERM') throw e; // Windows without the symlink privilege: the junction below still runs
  }
  fs.symlinkSync(out, path.join(dir, 'j'), 'junction');
  assert.equal(
    confinedAnswer(dir, { tool: 'Edit', detail: path.join(dir, 'j', 'scene.html') }).allow,
    false,
    'junction'
  );
  fs.mkdirSync(file);
  assert.equal(confinedAnswer(dir, { tool: 'Edit', detail: file }).allow, false, 'a folder named scene.html');
});

test('confinedAnswer + Codex: a patch that moves, deletes or touches another file is refused', () => {
  const dir = tmp();
  const file = path.join(dir, 'scene.html');
  const ask = (changes) => confinedAnswer(dir, { tool: 'edit', detail: changesText(changes), changes }).allow;
  const ch = (c) => fileChange(c);
  assert.equal(ask([ch({ path: file, kind: { type: 'add' } })]), true);
  assert.equal(ask([ch({ path: file, kind: { type: 'update', move_path: null } })]), true);
  const moved = ch({ path: file, kind: { type: 'update', move_path: path.join(dir, '.claude', 'settings.json') } });
  assert.equal(moved.movePath, path.join(dir, '.claude', 'settings.json'));
  assert.match(changesText([moved]), /movido para .*settings\.json/);
  assert.equal(ask([moved]), false, '*** Move to: out of scene.html');
  assert.equal(ask([ch({ path: file, kind: { type: 'update', move_path: file } })]), false, 'any move at all');
  assert.equal(ask([ch({ path: file, kind: { type: 'delete' } })]), false, 'delete');
  assert.equal(ask([ch({ path: file, kind: { type: 'other' } })]), false, 'unknown kind');
  assert.equal(
    ask([
      ch({ path: file, kind: { type: 'add' } }),
      ch({ path: path.join(dir, 'opencode.json'), kind: { type: 'add' } }),
    ]),
    false
  );
  assert.equal(ask([]), false, 'no change known (approval before item/started, or a grantRoot)');
});

test('confinedAnswer + OpenCode: an apply_patch that moves scene.html elsewhere is refused', () => {
  const dir = tmp();
  const file = path.join(dir, 'scene.html');
  const ask = (files) =>
    confinedAnswer(dir, { tool: 'edit', detail: 'scene.html', changes: patchChanges({ files }) }).allow;
  assert.equal(patchChanges({ filepath: file }), null, 'a plain edit has no list');
  assert.equal(ask([{ filePath: file, type: 'update' }]), true);
  assert.equal(ask([{ filePath: file, type: 'add' }]), true);
  const dest = path.join(dir, '.opencode', 'plugin', 'x.js');
  assert.equal(ask([{ filePath: file, type: 'move', movePath: dest }]), false, 'the filepath shows only scene.html');
  assert.equal(ask([{ filePath: file, type: 'update', movePath: dest }]), false);
  assert.equal(ask([{ filePath: file, type: 'delete' }]), false);
  assert.equal(ask([{ filePath: path.join(dir, 'opencode.json'), type: 'add' }]), false);
});

test('command: a confined chat edits through VeSTA, runs no commands, reaches no web and loads no folder config', () => {
  const chat = (provider) => ({ provider, mode: 'edit', confine: true, messages: [] });
  const endpoint = { url: 'http://127.0.0.1:1/mcp', token: 't' };
  const claude = command(chat('claude'), 'claude.exe', endpoint).args.join(' ');
  assert.match(
    claude,
    /--permission-mode default --permission-prompt-tool stdio --setting-sources user --strict-mcp-config --disallowedTools/
  );
  for (const t of CONFINED_DENIED_TOOLS) assert.ok(claude.includes(t), t);
  assert.ok(!claude.includes('bypassPermissions') && !claude.includes('acceptEdits'));
  assert.ok(!claude.includes('--mcp-config') && !claude.includes('--allowedTools'), 'no MCP server');
  const codex = command(chat('codex'), 'codex.exe', endpoint);
  assert.deepEqual(codex.thread, { approvalPolicy: 'on-request', sandbox: 'read-only' });
  assert.ok(!codex.args.join(' ').includes('mcp_servers'), 'no MCP server');
  const oc = command(chat('opencode'), 'opencode.exe', endpoint);
  const perm = JSON.parse(oc.env.OPENCODE_PERMISSION);
  assert.equal(perm.edit, 'ask');
  for (const k of ['bash', 'webfetch', 'websearch', 'external_directory']) assert.equal(perm[k], 'deny', k);
  assert.equal(oc.env.OPENCODE_DISABLE_PROJECT_CONFIG, '1');
  assert.equal(oc.agent, 'build');
  const free = command({ provider: 'opencode', mode: 'edit', messages: [] }, 'opencode.exe');
  assert.equal(free.env.OPENCODE_DISABLE_PROJECT_CONFIG, undefined, 'only the confined chat');
  assert.throws(() => command(chat('drael'), 'node.exe'), /Drael não tem como limitar/);
});

// ---- review --------------------------------------------------------------------------------------------------------
const CAST = S.sceneMembers({
  members: [
    { id: 'lider', name: 'Líder', role: 'planeja', lead: true },
    { id: 'dev', name: 'Dev', role: 'implementa' },
  ],
});
const IDS = CAST.map((m) => m.id);
const GOOD = {
  type: 'ready',
  seats: { lider: { x: 400, y: 640 }, dev: { x: 800, y: 640 }, voce: { x: 1200, y: 700 } },
  anchors: { lider: [400, 520], dev: [800, 520], voce: [1200, 580] },
};

test('review: what the ready lacks, layout warnings, motion and whether a round passes', () => {
  assert.deepEqual(R.readyProblems(GOOD, IDS), []);
  assert.match(R.readyProblems(null, IDS)[0], /não mandou/);
  const lacking = { ...GOOD, seats: { lider: GOOD.seats.lider, dev: { x: 9999, y: 1 } } };
  assert.deepEqual(R.readyProblems(lacking, IDS), [
    'o seat de "dev" está fora de 1600 x 900 ou não é {x, y}',
    'falta o seat de "voce"',
  ]);
  assert.deepEqual(R.layoutWarnings(GOOD, CAST), []);
  const crowded = {
    seats: { lider: { x: 400, y: 640 }, dev: { x: 450, y: 650 }, voce: { x: 1220, y: 380 } },
    anchors: { lider: [400, 520], dev: [430, 520], voce: [1200, 500] },
  };
  const w = R.layoutWarnings(crowded, CAST).join(' | ');
  assert.match(w, /etiquetas de Líder e Dev se sobrepõem/);
  assert.match(w, /seat de Você está acima do anchor/);
  assert.match(w, /anchors de Líder e Dev estão quase no mesmo lugar/);
  assert.match(w, /etiqueta de Você provavelmente cobre o rosto de si mesmo/);
  const edge = { seats: { ...GOOD.seats, voce: { x: 1580, y: 700 } }, anchors: GOOD.anchors };
  assert.match(R.layoutWarnings(edge, CAST).join(), /etiqueta de Você sai da mesa/);
  const a = Buffer.alloc(400),
    b = Buffer.from(a);
  b.fill(255, 0, 40); // 10 of 100 pixels
  assert.equal(R.changedPct(a, b), 10);
  assert.equal(R.changedPct(a, Buffer.alloc(8)), 0);
  assert.equal(R.passes({ ready: true, errors: [], problems: [] }), true);
  assert.equal(R.passes({ ready: true, errors: ['console: x'], problems: [] }), false);
  assert.equal(R.passes({ ready: false, errors: [], problems: [] }), false);
  assert.equal(R.passes({ ready: true, valid: false, errors: [], problems: [] }), false);
});

test('review: the first request carries the person, the team, the guide; the review the measures and captures', () => {
  const first = R.firstText({ request: 'faroeste', cast: CAST, base: 'Pixel art', rounds: 3, guide: 'GUIA X' });
  assert.match(first, /PEDIDO DA PESSOA: faroeste/);
  assert.match(first, /- lider: Líder, planeja \(líder\)/);
  assert.match(first, /- voce: Você/);
  assert.match(first, /estilo pronto "Pixel art"/);
  assert.match(first, /SOMENTE o arquivo scene\.html/);
  assert.match(first, /3 rodada/);
  assert.match(first, /GUIA X$/);
  assert.match(R.firstText({ request: 'x', cast: CAST, base: null, rounds: 1, guide: '' }), /esqueleto mínimo/);
  const result = {
    ready: true,
    readyMs: 42,
    fps: 58,
    motion: { idle: 1.5, working: 3 },
    still: { idle: ['Dev'] },
    errors: [],
    problems: [],
    warnings: ['as etiquetas de A e B se sobrepõem'],
  };
  const shots = [{ name: 'cena-idle.jpg', label: 'a mesa inteira' }];
  const seen = R.reviewText({ round: 1, rounds: 3, result, vision: true, shots });
  assert.match(seen, /RODADA 1 de 3[\s\S]*PASSOU/);
  assert.match(seen, /ready em 42 ms/);
  assert.match(seen, /quadros por segundo da cena \(canvas desenhado na CPU, sem GPU\): 58 \(alvo 60, mínimo 50\)/);
  assert.match(seen, /parado 1,5% · trabalhando 3%/);
  assert.match(seen, /sem movimento visível em "parado": Dev/);
  assert.match(seen, /aviso: as etiquetas/);
  assert.match(seen, /CAPTURAS ANEXADAS[\s\S]*cena-idle\.jpg: a mesa inteira/);
  assert.doesNotMatch(seen, /última rodada/);
  const blind = R.reviewText({
    round: 2,
    rounds: 3,
    result: { ready: false, errors: ['console: boom'], problems: ['a cena não mandou `ready` em 5 s'] },
    vision: false,
    shots,
  });
  assert.match(blind, /NÃO PASSOU/);
  assert.match(blind, /não recebe imagens: use só as medidas/);
  assert.match(blind, /ERRO: console: boom/);
  assert.match(blind, /PROBLEMA: a cena não mandou/);
  assert.match(
    blind,
    /CORREÇÕES OBRIGATÓRIAS[\s\S]*1\. Resolva: a cena não mandou \`ready\`[\s\S]*2\. Elimine o erro: console: boom/
  );
  assert.match(
    blind,
    /última rodada\. Pode mudar sem medo: se ela quebrar a cena, o VeSTA fica com a última rodada que passou/
  );
  assert.doesNotMatch(blind, /não arrisque/);
  assert.doesNotMatch(seen, /NÃO alterou/);
  assert.match(
    R.reviewText({ round: 2, rounds: 3, result, vision: true, changed: false }),
    /você NÃO alterou scene\.html/
  );
});

test('review: low fps, frozen states, tags over faces and a heavy file become concrete fixes', () => {
  const fixes = R.fixList({
    ready: true,
    fps: 23,
    worstFrameMs: 70,
    motion: { idle: 0.3, working: 4 },
    still: { talking: ['Kai', 'Lia'] },
    warnings: [
      'a etiqueta de Kai provavelmente cobre o rosto de Lia',
      'a etiqueta de Você sai da mesa (seat perto demais da borda)',
    ],
    errors: [],
    problems: [],
    bytes: 600 * 1024,
  });
  assert.equal(fixes.length, 6, fixes.join('\n'));
  assert.match(fixes[0], /23 quadros\/s[\s\S]*mínimo 50[\s\S]*canvas fora da tela[\s\S]*shadowBlur/);
  assert.match(fixes[1], /"parado" quase não se mexe \(0,3%/);
  assert.match(fixes[2], /Sem movimento visível em "falando": Kai, Lia/);
  assert.match(fixes[3], /cobre o rosto de Lia\. Mova o seat/);
  assert.match(fixes[4], /sai da mesa[\s\S]*para dentro/);
  assert.match(fixes[5], /600 KB/);
  assert.deepEqual(
    R.fixList({
      ready: true,
      fps: 60,
      motion: { idle: 3 },
      still: {},
      warnings: [],
      errors: [],
      problems: [],
      bytes: 1000,
    }),
    []
  );
  assert.match(R.insistText(fixes), /sem alterar scene\.html[\s\S]*1\. A cena roda a 23/);
  assert.match(R.insistText([]), /três melhorias concretas/);
});

// ---- the loop of rounds --------------------------------------------------------------------------------------------
const SCENE = (tag) => '<!doctype html><title>Faroeste ' + tag + '</title><script>/* ' + tag + ' */</script>';
// A store with one team, a fake AI (each turn runs `edit(dir, k)` on the work folder) and a fake renderer that answers
// from `results` (one per round; true = passes).
function genSetup({ edit = (dir, k) => fs.writeFileSync(path.join(dir, 'scene.html'), SCENE(k)), results = [] } = {}) {
  const team = {
    id: 't1',
    name: 'Equipe',
    members: [
      { id: 'lider', name: 'Líder', role: 'planeja', lead: true },
      { id: 'dev', name: 'Dev', role: 'implementa' },
    ],
  };
  const events = [],
    turns = [],
    renders = [],
    applied = [];
  let session = null,
    hold = null;
  const asker = {
    session(opts) {
      let k = 0,
        cancelled = false,
        reject = null;
      session = {
        opts,
        closed: false,
        async turn(text, { files = [] } = {}) {
          if (cancelled) throw new Error('Cancelado.');
          k++;
          turns.push({ text, files: files.map((f) => path.basename(f)), exist: files.every((f) => fs.existsSync(f)) });
          if (hold && hold.round === k)
            await new Promise((res, rej) => {
              hold.release = res;
              reject = rej;
            });
          edit(opts.workdir, k);
          return 'feito ' + k;
        },
        cancel() {
          cancelled = true;
          reject?.(new Error('Cancelado.'));
        },
        close() {
          session.closed = true;
        },
      };
      return session;
    },
  };
  const render = async ({ html, cast, outDir }) => {
    renders.push({ html, cast: cast.map((m) => m.id), outDir });
    fs.mkdirSync(outDir, { recursive: true });
    const file = path.join(outDir, 'cena-idle.jpg');
    fs.writeFileSync(file, 'jpg');
    const ok = results[renders.length - 1];
    return {
      ready: ok !== 'noready',
      readyMs: 30,
      fps: 60,
      motion: { idle: 2 },
      still: {},
      errors: ok === true ? [] : ['console: Uncaught TypeError'],
      problems: [],
      warnings: [],
      shots: [{ name: 'cena-idle.jpg', label: 'a mesa', file }],
      thumb: 'data:image/jpeg;base64,AA',
    };
  };
  const drafts = createDrafts();
  const ctx = { store: { state: { teams: [team] } }, teamScenes: { drafts } };
  const gen = G.createSceneGenerator(ctx, {
    asker,
    render,
    emit: (e) => events.push(e),
    tmp: tmp(),
    visual: { applyScene: (a) => applied.push(a) },
  });
  const finished = () =>
    new Promise((resolve) => {
      const poll = () => (gen.status({ id: 't1' })?.status === 'running' ? setTimeout(poll, 5) : resolve());
      poll();
    });
  return {
    gen,
    ctx,
    drafts,
    events,
    turns,
    renders,
    applied,
    finished,
    session: () => session,
    holdRound: (round) => (hold = { round }),
    release: () => hold.release(),
  };
}

test('rounds: the AI edits scene.html, VeSTA checks each round and sends the captures back; apply saves the last', async () => {
  const s = genSetup({ results: [true, true] });
  const v = s.gen.start({ id: 't1', prompt: 'faroeste', base: 'pixel', provider: 'claude', model: 'm', rounds: 2 });
  assert.equal(v.status, 'running');
  assert.equal(v.rounds, 2);
  const workdir = s.session().opts.workdir;
  assert.ok(path.basename(path.dirname(workdir)).startsWith(G.PREFIX));
  assert.deepEqual({ mode: s.session().opts.mode, confine: s.session().opts.confine }, { mode: 'edit', confine: true });
  await s.finished();
  const g = s.gen.status({ id: 't1' });
  assert.equal(g.status, 'done', g.error);
  assert.deepEqual(g.passed, [1, 2]);
  assert.equal(g.candidate.name, 'Faroeste 2');
  assert.equal(g.candidate.round, 2);
  assert.ok(g.candidate.url.startsWith('vesta-scene://draft/'));
  assert.equal(g.thumb, 'data:image/jpeg;base64,AA');
  // The draft is served while the generation exists.
  assert.equal(sceneFor(g.candidate.url, { drafts: s.drafts }), SCENE(2));
  // Round 1: the request and the guide; round 2: the review with the captures (that existed when sent).
  assert.equal(s.turns.length, 2);
  assert.match(s.turns[0].text, /PEDIDO DA PESSOA: faroeste[\s\S]*estilo pronto "Pixel art"[\s\S]*1\. Protocolo/);
  assert.deepEqual(s.turns[0].files, []);
  assert.match(s.turns[1].text, /RODADA 1 de 2[\s\S]*PASSOU[\s\S]*cena-idle\.jpg/);
  assert.deepEqual(s.turns[1].files, ['cena-idle.jpg']);
  assert.equal(s.turns[1].exist, true);
  assert.deepEqual(s.renders[0].cast, ['lider', 'dev', 'voce']);
  // The work folder had the guide, the team and the review; it is gone, and so is the hidden chat.
  assert.ok(!fs.existsSync(path.dirname(workdir)), 'the whole temporary folder went');
  assert.equal(s.session().closed, true);
  const phases = s.events.map((e) => e.gen.round + ':' + (e.gen.phase || e.gen.status));
  assert.deepEqual(phases, [
    '1:drawing',
    '1:checking',
    '1:checking',
    '2:drawing',
    '2:checking',
    '2:checking',
    '2:done',
  ]);
  assert.ok(s.events.every((e) => e.type === 'team-scene-gen' && e.teamId === 't1'));
  s.gen.apply({ id: 't1', genId: g.genId });
  assert.deepEqual(s.applied, [
    { id: 't1', html: SCENE(2), name: 'Faroeste 2', prompt: 'faroeste', provider: 'claude', model: 'm' },
  ]);
  assert.equal(s.gen.status({ id: 't1' }), null);
  assert.equal(s.drafts.size, 0, 'the draft went with it');
  assert.throws(() => s.gen.apply({ id: 't1' }), /não está mais disponível/);
});

test('rounds: the work folder holds only scene.html (the style or the skeleton); guide and cast go in the text', async () => {
  let seen = null;
  const s = genSetup({
    results: [true],
    edit: (dir) => {
      seen = { scene: fs.readFileSync(path.join(dir, 'scene.html'), 'utf8'), files: fs.readdirSync(dir) };
    },
  });
  s.gen.start({ id: 't1', prompt: 'x', base: null, provider: 'codex', rounds: 1 });
  await s.finished();
  assert.match(seen.scene, /Esqueleto mínimo que segue o protocolo/);
  assert.equal(S.validateScene(seen.scene).ok, true, 'the skeleton itself is a valid scene');
  assert.deepEqual(seen.files, ['scene.html']);
  const first = s.turns[0].text;
  for (const g of G.readGuide(path.join(__dirname, '..', 'electron', 'teams', 'scene-guide')))
    assert.ok(first.includes(g.text.slice(0, 200)), g.name);
  assert.match(first, /- lider: Líder, planeja \(líder\)/);
  assert.match(first, /- voce: Você/);
  assert.doesNotMatch(first, /equipe\.json|guia\/|revisao\//);
  const workdir = s.session().opts.workdir;
  assert.ok(!s.renders[0].outDir.startsWith(workdir + path.sep), 'captures outside the work folder');
  assert.equal(path.dirname(path.dirname(s.renders[0].outDir)), path.dirname(workdir), 'beside it, in revisao/');
  assert.equal(s.gen.status({ id: 't1' }).candidate.name, 'Cena nova', 'the skeleton title when the AI keeps it');
});

test('rounds: everything but scene.html is wiped from the work folder before each turn and each render', async () => {
  const seen = [];
  const s = genSetup({
    results: [true, true, true],
    edit: (dir, k) => {
      seen.push(fs.readdirSync(dir).sort());
      fs.writeFileSync(path.join(dir, 'scene.html'), SCENE(k));
      fs.mkdirSync(path.join(dir, '.claude'), { recursive: true });
      fs.writeFileSync(path.join(dir, '.claude', 'settings.json'), '{"hooks":{}}');
      fs.mkdirSync(path.join(dir, '.opencode', 'plugin'), { recursive: true });
      fs.writeFileSync(path.join(dir, '.opencode', 'plugin', 'x.js'), 'x');
      fs.writeFileSync(path.join(dir, 'opencode.json'), '{}');
      fs.writeFileSync(path.join(dir, '.mcp.json'), '{}');
      if (k === 2) {
        // A scene.html that is a hard link to a file outside: it is not read and goes away.
        const out = path.join(tmp(), 'fora.html');
        fs.writeFileSync(out, SCENE('fora'));
        fs.rmSync(path.join(dir, 'scene.html'));
        fs.linkSync(out, path.join(dir, 'scene.html'));
      }
    },
  });
  s.gen.start({ id: 't1', prompt: 'x', provider: 'claude', rounds: 3 });
  await s.finished();
  assert.deepEqual(seen[0], ['scene.html']);
  assert.deepEqual(seen[1], ['scene.html'], 'round 1 left config files: gone before turn 2');
  assert.deepEqual(seen[2], [], 'the hard-linked scene.html was removed, not kept');
  assert.deepEqual(
    s.renders.map((r) => r.html),
    [SCENE(1), SCENE(3)],
    'round 2 had no plain scene.html: nothing rendered'
  );
  const g = s.gen.status({ id: 't1' });
  assert.deepEqual(g.passed, [1, 3]);
});

test('rounds: a review round that changes nothing is asked again directly; each round is logged', async () => {
  const s = genSetup({
    results: [true, true],
    edit: (dir, k) => k !== 2 && fs.writeFileSync(path.join(dir, 'scene.html'), SCENE(k)),
  });
  s.gen.start({ id: 't1', prompt: 'x', provider: 'claude', rounds: 2 });
  await s.finished();
  assert.equal(s.turns.length, 3, 'round 2 had a second, direct turn');
  assert.match(s.turns[2].text, /respondeu sem alterar scene\.html/);
  assert.equal(s.turns[2].files.length, 0);
  assert.deepEqual(
    s.renders.map((r) => r.html),
    [SCENE(1), SCENE(3)]
  );
  const g = s.gen.status({ id: 't1' });
  assert.deepEqual(
    g.history.map(({ round, changed, insisted, reply, error }) => ({ round, changed, insisted, reply, error })),
    [
      { round: 1, changed: true, insisted: false, reply: 'feito 1', error: '' },
      { round: 2, changed: true, insisted: true, reply: 'feito 3', error: '' },
    ]
  );
  assert.equal(g.candidate.round, 2);
  assert.ok(s.events.some((e) => e.gen.phase === 'insisting' && /refazendo/.test(e.gen.phaseLabel)));
});

test('rounds: when even the direct turn changes nothing, the next review says so', async () => {
  const s = genSetup({
    results: [true, true, true],
    edit: (dir, k) => k === 1 && fs.writeFileSync(path.join(dir, 'scene.html'), SCENE(k)),
  });
  s.gen.start({ id: 't1', prompt: 'x', provider: 'claude', rounds: 3 });
  await s.finished();
  const g = s.gen.status({ id: 't1' });
  assert.deepEqual(
    g.history.map((h) => [h.round, h.changed, h.insisted]),
    [
      [1, true, false],
      [2, false, true],
      [3, false, true],
    ]
  );
  assert.match(s.turns[3].text, /RODADA 2 de 3[\s\S]*você NÃO alterou scene\.html/);
  assert.equal(g.status, 'done');
});

test('keepOnlyScene / readScene: only a plain scene.html stays and is read', () => {
  const dir = tmp(),
    out = tmp();
  fs.writeFileSync(path.join(dir, 'scene.html'), 'ok');
  fs.writeFileSync(path.join(dir, 'outro.html'), 'x');
  fs.mkdirSync(path.join(dir, '.claude'));
  fs.writeFileSync(path.join(dir, '.claude', 'settings.json'), '{}');
  fs.symlinkSync(out, path.join(dir, 'j'), 'junction');
  fs.writeFileSync(path.join(out, 'keep.txt'), 'k');
  assert.deepEqual(G.keepOnlyScene(dir).sort(), ['.claude', 'j', 'outro.html']);
  assert.deepEqual(fs.readdirSync(dir), ['scene.html']);
  assert.ok(fs.existsSync(path.join(out, 'keep.txt')), 'a junction goes, not what it points to');
  assert.equal(G.readScene(dir), 'ok');
  fs.rmSync(path.join(dir, 'scene.html'));
  fs.symlinkSync(out, path.join(dir, 'scene.html'), 'junction');
  assert.equal(G.readScene(dir), '');
  assert.deepEqual(G.keepOnlyScene(dir), ['scene.html']);
  assert.ok(fs.existsSync(path.join(out, 'keep.txt')));
  assert.equal(G.readScene(dir), '');
});

test('rounds: a later round that breaks the scene leaves the last one that passed', async () => {
  const s = genSetup({ results: [true, false, 'noready'] });
  s.gen.start({ id: 't1', prompt: 'x', provider: 'claude', rounds: 3 });
  await s.finished();
  const g = s.gen.status({ id: 't1' });
  assert.equal(g.status, 'done');
  assert.deepEqual(g.passed, [1]);
  assert.equal(g.candidate.round, 1);
  assert.equal(s.drafts.get(g.candidate.url.split('/').pop()), SCENE(1));
  assert.match(s.turns[2].text, /RODADA 2 de 3[\s\S]*NÃO PASSOU[\s\S]*ERRO: console: Uncaught TypeError/);
  assert.match(g.measures.join('\n'), /SEM ready/);
});

test('rounds: none passes -> a clear error and nothing to apply; a document refused is not even rendered', async () => {
  const s = genSetup({
    results: [false],
    edit: (dir, k) =>
      fs.writeFileSync(path.join(dir, 'scene.html'), k === 1 ? '<img src="https://x.test/a.png">' : SCENE(k)),
  });
  s.gen.start({ id: 't1', prompt: 'x', provider: 'claude', rounds: 2 });
  await s.finished();
  const g = s.gen.status({ id: 't1' });
  assert.equal(g.status, 'error');
  assert.match(g.error, /Nenhuma rodada passou[\s\S]*mantido/);
  assert.equal(g.candidate, null);
  assert.equal(s.renders.length, 1, 'round 1 was refused before rendering');
  assert.match(s.turns[1].text, /documento recusado: a cena não pode carregar nada da rede/);
  assert.equal(s.drafts.size, 0);
  assert.throws(() => s.gen.apply({ id: 't1' }), /não está mais disponível/);
});

test('rounds: cancel in the middle stops the AI, keeps nothing and removes the folder; one at a time per team', async () => {
  const s = genSetup({ results: [true, true] });
  s.holdRound(2);
  s.gen.start({ id: 't1', prompt: 'x', provider: 'opencode', rounds: 2 });
  assert.throws(() => s.gen.start({ id: 't1', prompt: 'y', provider: 'claude' }), /Já tem uma cena/);
  while (s.turns.length < 2) await new Promise((r) => setTimeout(r, 5));
  const workdir = s.session().opts.workdir;
  assert.equal(s.gen.cancel({ id: 't1' }), true);
  await s.finished();
  const g = s.gen.status({ id: 't1' });
  assert.equal(g.status, 'cancelled');
  assert.equal(g.error, '');
  assert.equal(g.candidate, null, 'round 1 passed but a cancelled generation keeps nothing');
  assert.equal(s.drafts.size, 0);
  assert.ok(!fs.existsSync(path.dirname(workdir)), 'the whole temporary folder went');
  assert.equal(s.session().closed, true);
  assert.equal(s.gen.cancel({ id: 't1' }), false);
  assert.equal(s.gen.discard({ id: 't1' }), true);
  assert.equal(s.gen.status({ id: 't1' }), null);
});

test('start: checks the request, the AI, the base and the rounds', () => {
  const s = genSetup();
  assert.throws(() => s.gen.start({ id: 't1', prompt: ' ', provider: 'claude' }), /pedido/);
  assert.throws(() => s.gen.start({ id: 't1', prompt: 'x', provider: 'drael' }), /Drael/);
  assert.throws(() => s.gen.start({ id: 't1', prompt: 'x', provider: '' }), /Escolha a IA/);
  assert.throws(() => s.gen.start({ id: 't1', prompt: 'x', provider: 'claude', base: 'nope' }), /estilo base/);
  assert.throws(() => s.gen.start({ id: 'zz', prompt: 'x', provider: 'claude' }), /Equipe não encontrada/);
  assert.deepEqual([0, 1, 3, 9, 'x'].map(G.clampRounds), [3, 1, 3, 5, 3]);
  assert.equal(G.titleOf('<title>  Velho   Oeste </title>'), 'Velho Oeste');
  assert.equal(G.titleOf('<p>sem</p>'), '');
});

test('drafts: random tokens, checked documents, served only while kept', () => {
  const d = createDrafts();
  const token = d.put(SCENE(1));
  assert.match(token, /^[a-f0-9]{32}$/);
  assert.equal(sceneFor(S.draftUrl(token), { drafts: d }), SCENE(1));
  assert.equal(sceneFor('vesta-scene://draft/' + 'a'.repeat(32), { drafts: d }), null);
  assert.equal(S.draftUrl('../x'), null);
  assert.throws(() => d.put('<script src="https://x.test/a.js"></script>'), /rede/);
  d.drop(token);
  assert.equal(sceneFor(S.draftUrl(token), { drafts: d }), null);
});

test('confinedAnswer: a request to write under a whole root (Codex grantRoot) or a patch move is refused', () => {
  const dir = tmp();
  const file = path.join(dir, 'scene.html');
  const changes = [{ path: file, kind: 'update', movePath: null }];
  assert.equal(confinedAnswer(dir, { tool: 'edit', changes }).allow, true);
  assert.equal(confinedAnswer(dir, { tool: 'edit', changes, grantRoot: 'C:\\' }).allow, false);
  // An OpenCode patch without metadata.files that moves something arrives as an unknown move.
  assert.equal(
    confinedAnswer(dir, { tool: 'edit', changes: [{ path: '', kind: 'move', movePath: '?' }] }).allow,
    false
  );
});

test('rounds: a turn that runs out of time after writing scene.html still has its scene checked', async () => {
  const s = genSetup({
    results: [true],
    edit: (dir, k) => {
      fs.writeFileSync(path.join(dir, 'scene.html'), SCENE(k));
      throw new Error('A IA demorou demais para responder.');
    },
  });
  s.gen.start({ id: 't1', prompt: 'x', provider: 'claude', rounds: 1 });
  await s.finished();
  const g = s.gen.status({ id: 't1' });
  assert.equal(g.status, 'done');
  assert.deepEqual(g.passed, [1]);
  assert.match(g.history[0].error, /demorou/);
  assert.equal(g.history[0].changed, true);
});
