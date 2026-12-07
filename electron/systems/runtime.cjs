// The Skill Systems VeSTA ships (systems/bundled/<id>: system.json and repo/, pinned to one commit) and what their
// programs need to run in a chat with the system on. Nothing here touches the person's own folders (~/.100x,
// ~/.agents, ~/.claude): each program keeps its settings in <system>/home.
//   seedBundled(lib, done)  installs or updates the shipped systems; done = state.bundledSystems { id: version | -1 }
//                           (-1: the person removed it, never put back)
//   writeShims(root, ...)   <root>/.bin/<id>/: the system's commands (100x and 100x.cmd) and vesta-judge, all run by
//                           VeSTA's own executable acting as Node; <root>/.bin/judge/: the judge and the runner files
//   chatEnv(...)            what a chat with the system on gets: those commands first on PATH and the adapter's settings
const fs = require('node:fs'),
  path = require('node:path');
const { FILES } = require('../runner/files.cjs');

const BUNDLED = path.join(__dirname, 'bundled');
const ELECTRON_DIR = path.join(__dirname, '..');

// What each shipped program needs: its commands (name -> script in repo/) and its settings, kept in <system>/home.
const ADAPTERS = {
  '100x': {
    commands: { '100x': 'repo/bin/100x.mjs' },
    env: (dir) => ({ X100_HOME: path.join(dir, 'home'), X100_SKILLS_DIR: path.join(dir, 'skills') }),
    // The judge is VeSTA's (vesta-judge: another AI in a disposable copy); nothing runs on a schedule by itself.
    settings(dir) {
      const file = path.join(dir, 'home', 'config.json');
      let cfg = {};
      try {
        cfg = JSON.parse(fs.readFileSync(file, 'utf8'));
      } catch {}
      cfg = {
        version: 1,
        ...cfg,
        review: { ...cfg.review, command: 'vesta-judge' },
        watchdog: { ...cfg.watchdog, mode: 'off' },
      };
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, JSON.stringify(cfg, null, 2));
    },
  },
};

function walk(dir, base = dir, out = []) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) walk(p, base, out);
    else if (e.isFile()) out.push({ path: path.relative(base, p).split(path.sep).join('/'), data: fs.readFileSync(p) });
  }
  return out;
}

// The shipped systems: [{ manifest, dir }].
function readBundled(dir = BUNDLED) {
  let names = [];
  try {
    names = fs.readdirSync(dir);
  } catch {}
  const out = [];
  for (const n of names)
    try {
      out.push({
        manifest: JSON.parse(fs.readFileSync(path.join(dir, n, 'system.json'), 'utf8')),
        dir: path.join(dir, n),
      });
    } catch {}
  return out;
}

// A shipped system as library.install() takes it: its skills from repo/skills, the whole repo for its programs.
function packageOf({ manifest, dir }) {
  const repo = walk(path.join(dir, 'repo'));
  const names = [...new Set(repo.map((f) => /^skills\/([^/]+)\/SKILL\.md$/.exec(f.path)?.[1]).filter(Boolean))];
  const skills = names.map((name) => {
    const pre = 'skills/' + name + '/';
    return {
      name,
      text: repo.find((f) => f.path === pre + 'SKILL.md').data.toString('utf8'),
      files: repo
        .filter((f) => f.path.startsWith(pre) && f.path !== pre + 'SKILL.md')
        .map((f) => ({ path: f.path.slice(pre.length), data: f.data })),
    };
  });
  return {
    ...manifest,
    skills,
    repo,
    trusted: { commit: manifest.origin?.commit || '', at: Date.now(), by: 'vesta' },
  };
}

// -> the new `done` when something was installed, else null.
function seedBundled(lib, done = {}, { dir = BUNDLED } = {}) {
  const next = { ...done };
  let changed = false;
  for (const b of readBundled(dir)) {
    const { id, version } = b.manifest;
    if (next[id] === -1 || (next[id] >= version && lib.get(id))) continue;
    lib.install(packageOf(b), { replace: true });
    next[id] = version;
    changed = true;
  }
  return changed ? next : null;
}

const slash = (p) => p.split(path.sep).join('/');
const shims = (exe, script) => ({
  sh:
    '#!/bin/sh\n# Gerado pelo VeSTA.\nELECTRON_RUN_AS_NODE=1 exec "' + slash(exe) + '" "' + slash(script) + '" "$@"\n',
  cmd: [
    '@echo off',
    'rem Gerado pelo VeSTA.',
    'setlocal',
    'set ELECTRON_RUN_AS_NODE=1',
    '"' + exe + '" "' + script + '" %*',
    '',
  ].join('\r\n'),
});
function writeShim(dir, name, exe, script) {
  const s = shims(exe, script);
  fs.writeFileSync(path.join(dir, name), s.sh, { mode: 0o755 });
  fs.writeFileSync(path.join(dir, name + '.cmd'), s.cmd);
}

// Written again on every start (VeSTA's executable moves on an update). systems: the library's list.
function writeShims(root, systems, { exe = process.execPath } = {}) {
  const bin = path.join(root, '.bin');
  const judgeDir = path.join(bin, 'judge');
  fs.mkdirSync(judgeDir, { recursive: true });
  for (const [name, from] of [...FILES, ['judge.cjs', 'systems/judge.cjs']])
    fs.writeFileSync(path.join(judgeDir, name), fs.readFileSync(path.join(ELECTRON_DIR, from)));
  const judge = path.join(judgeDir, 'judge.cjs');
  for (const s of systems) {
    const ad = ADAPTERS[s.adapter];
    if (!ad || s.origin?.kind !== 'vesta') continue;
    const dir = path.join(bin, s.id);
    fs.mkdirSync(dir, { recursive: true });
    for (const [name, script] of Object.entries(ad.commands)) writeShim(dir, name, exe, path.join(root, s.id, script));
    writeShim(dir, 'vesta-judge', exe, judge);
    ad.settings(path.join(root, s.id));
  }
  return bin;
}

// The PATH key as the environment spells it (Path on Windows).
function prependPath(env, dir) {
  const key = Object.keys(env).find((k) => k.toUpperCase() === 'PATH') || 'PATH';
  env[key] = dir + path.delimiter + (env[key] || '');
  return env;
}

// env (mutated): the chat's environment. judge: { provider, model, exe, args } that vesta-judge calls.
function chatEnv(root, meta, env, judge) {
  const ad = meta && ADAPTERS[meta.adapter];
  if (!ad || meta.origin?.kind !== 'vesta') return env;
  prependPath(env, path.join(root, '.bin', meta.id));
  Object.assign(env, ad.env(path.join(root, meta.id)));
  if (judge) env.VESTA_JUDGE = JSON.stringify(judge);
  return env;
}

module.exports = { seedBundled, readBundled, packageOf, writeShims, chatEnv, prependPath, ADAPTERS, BUNDLED };
