// Skill Systems in VeSTA (Skills → Sistemas): the systems kept (library.cjs), the ones found among the skills the
// AIs already have (detect.cjs) and the import (GitHub link pinned to a commit, a folder, a group found). A system
// with scripts or programs is installed only when the person says they trust that exact origin; VeSTA itself runs
// none of it (only the programs of a system it ships, through its adapter: runtime.cjs).
// deps (tests): { net, native() -> items [{ provider, name, description, label, dir }], bundled, exe }
const fs = require('node:fs'),
  path = require('node:path');
const { randomUUID } = require('node:crypto');
const { UserError } = require('../app/errors.cjs');
const F = require('../skills/format.cjs');
const G = require('../skills/github.cjs');
const { createSystemLibrary, idOf } = require('./library.cjs');
const { detectSystems } = require('./detect.cjs');
const src = require('./sources.cjs');
const R = require('./runtime.cjs');
const A = require('../shared/agents.cjs');
const S = require('../shared/systems.cjs');

function createSystems(ctx, { root, deps = {} } = {}) {
  const lib = createSystemLibrary(root);
  const net = deps.net || G.githubNet({ gh: deps.gh });
  const native =
    deps.native ||
    (() => {
      const n = ctx.skills?.nativeList() || { claude: [], codex: [], opencode: [] };
      return [...n.claude, ...n.codex, ...n.opencode];
    });
  const scans = new Map();
  const changed = () => ctx.sync?.();

  const found = () => detectSystems(native());

  // What the screen shows of a candidate before installing it.
  const preview = (scanId, c) => ({
    scanId,
    name: c.name,
    description: c.description,
    entry: c.entry,
    origin: c.origin,
    tools: c.tools,
    exists: !!lib.get(idOf(c.name)),
    skills: c.skills.map((k) => ({
      name: k.name,
      description: k.description,
      files: k.files.length,
      skipped: k.skipped.length,
      scripts: k.hasScripts,
      tokens: F.tokens(k.text),
    })),
  });

  // input: { kind: 'github', url } | { kind: 'folder', path } | { kind: 'found', key }
  async function scan(input = {}) {
    let c;
    if (input.kind === 'github') c = await src.fromGithub(input.url, net);
    else if (input.kind === 'folder') c = src.fromFolder(String(input.path || ''));
    else if (input.kind === 'found') {
      const g = found().find((x) => x.key === input.key);
      if (!g) throw new UserError('Esse sistema não está mais nas suas IAs.');
      c = src.fromDirs(
        g.skills.map((k) => k.dir),
        { name: g.name, label: g.label, remote: g.remote, commit: g.commit }
      );
      c.entry = g.entry;
    } else throw new UserError('Origem de sistema desconhecida');
    const scanId = randomUUID();
    for (const [id] of [...scans].slice(0, Math.max(0, scans.size - 3))) scans.delete(id);
    scans.set(scanId, c);
    return preview(scanId, c);
  }

  // { scanId, name, entry, trust }: a system that brings scripts needs the person's trust in that origin.
  function install({ scanId, name, entry, trust = false, replace = false } = {}) {
    const c = scans.get(scanId);
    if (!c) throw new UserError('A leitura expirou. Leia o sistema de novo.');
    if (c.tools && !trust)
      throw new UserError('Este sistema traz scripts. Confirme que confia nesta origem para instalar.');
    const meta = lib.install(
      {
        name: String(name || c.name).trim() || c.name,
        description: c.description,
        origin: c.origin,
        entry: entry || c.entry,
        skills: c.skills,
        tools: c.tools,
        trusted: c.tools ? { commit: c.origin.commit || '', at: Date.now() } : null,
      },
      { replace }
    );
    scans.delete(scanId);
    changed();
    return meta;
  }
  function set({ id, ...patch }) {
    const meta = lib.update(String(id || ''), patch);
    changed();
    return meta;
  }
  function remove({ id }) {
    const meta = lib.get(String(id || ''));
    if (meta) fs.rmSync(path.join(root, '.bin', meta.id), { recursive: true, force: true });
    if (meta?.origin.kind === 'vesta')
      ctx.store.state.bundledSystems = { ...(ctx.store.state.bundledSystems || {}), [meta.id]: -1 };
    lib.remove(String(id || ''));
    ctx.store?.saveSoon?.();
    changed();
  }
  // One system with its skills, for the drawer.
  function read({ id }) {
    const meta = lib.get(String(id || ''));
    if (!meta) throw new UserError('Sistema não encontrado');
    return { meta, entryText: lib.readSkill(meta.id, meta.entry), dir: lib.dir(meta.id) };
  }

  // The shipped systems (installed or updated once per version) and the commands their programs need, on every start.
  function seed() {
    try {
      const done = R.seedBundled(lib, ctx.store?.state.bundledSystems || {}, deps.bundled ? { dir: deps.bundled } : {});
      if (done) {
        ctx.store.state.bundledSystems = done;
        ctx.store.saveSoon?.();
      }
    } catch (e) {
      console.warn('[systems] sistema embutido não instalado:', e.message);
    }
    try {
      R.writeShims(root, lib.list(), { exe: deps.exe });
    } catch (e) {
      console.warn('[systems] comandos dos sistemas não escritos:', e.message);
    }
  }
  // The judge vesta-judge calls for a chat: another vendor when there is one, else a lighter model of the same.
  function judgeFor(chat) {
    const ok = (id) => !!(ctx.integrations?.[id]?.installed && ctx.integrations[id].exe);
    const pick =
      ['claude', 'codex'].find((id) => id !== chat.provider && ok(id)) ||
      (chat.provider !== 'drael' && ok(chat.provider) ? chat.provider : null);
    if (!pick) return null;
    const it = ctx.integrations[pick];
    return {
      provider: pick,
      model: pick === chat.provider ? A.checkModel({ provider: pick, model: chat.model }) : '',
      exe: it.exe,
      ...(it.runArgs ? { args: it.runArgs } : {}),
    };
  }
  // The system a chat has on, when it is still here and on.
  const active = (chat) => {
    const meta = chat?.system?.id ? lib.get(chat.system.id) : null;
    return meta?.enabled ? meta : null;
  };
  // env (mutated): what a chat with a shipped system on needs to run its programs.
  const chatEnv = (chat, env) => R.chatEnv(root, active(chat), env, active(chat) ? judgeFor(chat) : null);
  // Turns a system on in a chat (id) with its budget, or off (no id). The count restarts with each new system or budget.
  function use({ chatId, id, budget } = {}) {
    if (ctx.jobs?.has(chatId)) throw new UserError('Aguarde a resposta terminar para trocar o sistema');
    const chat = ctx.store.chat(chatId);
    if (!id) {
      delete chat.system;
      delete chat.systemBriefed;
    } else {
      const meta = lib.get(String(id));
      if (!meta) throw new UserError('Sistema não encontrado');
      if (!meta.enabled) throw new UserError('Ligue o sistema ' + meta.name + ' em Skills → Sistemas antes de usar');
      chat.system = { id: meta.id, name: meta.name, budget: S.normalizeBudget(budget), startedAt: 0, tokens: 0 };
      lib.used(meta.id);
    }
    ctx.store.save();
    changed();
  }
  // The text before the person's message: once per native session, and again when the system changed.
  function briefFor(chat, { fresh = false } = {}) {
    const meta = active(chat);
    if (!meta || (!fresh && chat.systemBriefed === meta.id)) return '';
    chat.systemBriefed = meta.id;
    return S.brief(meta, {
      entry: lib.readSkill(meta.id, meta.entry),
      dir: lib.dir(meta.id),
      budget: chat.system.budget,
      runs: !!(R.ADAPTERS[meta.adapter] && meta.origin.kind === 'vesta'),
    });
  }

  return {
    lib,
    seed,
    judgeFor,
    active,
    chatEnv,
    use,
    briefFor,
    list: () => lib.list(),
    found,
    scan,
    install,
    set,
    remove,
    read,
    root: path.resolve(root),
  };
}

module.exports = { createSystems };
