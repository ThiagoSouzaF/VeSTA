// Skill Systems among the skills each AI already has (Skills → Na sua IA): skills that came together. Read only.
// The signals, strongest first:
//   plugin    the same installed plugin (its manifest already says they belong together)
//   git       folders that lead, through their links, to the same git checkout (installers link a clone)
//   prefixo   names hanging from one of them ("100x", "100x-judge", "100x-solo") in the same folder
//   citações  their texts call each other ("/100x-judge"): strengthens the others
// -> [{ key, name, label, providers[], remote, commit, signals[], entry, skills: [{ name, description, dir }] }]
const fs = require('node:fs'),
  path = require('node:path');
const { gitInfo, guessEntry, guessName, mentionsOf } = require('./sources.cjs');

const HEAD = 16384;
const head = (file) => {
  try {
    const fd = fs.openSync(file, 'r');
    try {
      const buf = Buffer.alloc(HEAD);
      return buf.subarray(0, fs.readSync(fd, buf, 0, HEAD, 0)).toString('utf8');
    } finally {
      fs.closeSync(fd);
    }
  } catch {
    return '';
  }
};
const real = (p) => {
  try {
    return fs.realpathSync(p);
  } catch {
    return p;
  }
};

function detectSystems(items, { git = gitInfo } = {}) {
  const groups = new Map();
  const add = (key, base, item, signal) => {
    const g = groups.get(key) || { key, ...base, providers: new Set(), signals: new Set([signal]), skills: new Map() };
    g.providers.add(item.provider);
    if (!g.skills.has(item.name)) g.skills.set(item.name, item);
    groups.set(key, g);
  };
  const loose = [];
  for (const item of items) {
    if (/^plugin /.test(item.label)) {
      add('plugin:' + item.label, { name: item.label.slice(7), label: item.label }, item, 'plugin');
      continue;
    }
    const g = git(real(item.dir));
    // The folder of the AI itself is not an origin (a dotfiles repository holding ~/.claude, say).
    const own = g && path.resolve(path.dirname(item.dir)) === path.resolve(g.root);
    if (g && !own) {
      add(
        'git:' + g.root.toLowerCase(),
        { name: path.basename(g.root), label: g.remote || g.root, remote: g.remote, commit: g.commit },
        item,
        'git'
      );
      continue;
    }
    loose.push(item);
  }
  // Names hanging from one of them, in the same folder of the same AI.
  const byPlace = new Map();
  for (const item of loose) {
    const k = item.provider + '|' + path.dirname(item.dir);
    byPlace.set(k, [...(byPlace.get(k) || []), item]);
  }
  for (const list of byPlace.values())
    for (const root of list) {
      const kids = list.filter((o) => o.name.startsWith(root.name + '-'));
      if (!kids.length) continue;
      for (const item of [root, ...kids])
        add('prefix:' + root.name, { name: root.name, label: root.label }, item, 'prefixo');
    }

  const out = [];
  for (const g of groups.values()) {
    if (g.skills.size < 2) continue;
    const skills = [...g.skills.values()].map((s) => ({ ...s, text: head(path.join(s.dir, 'SKILL.md')) }));
    if (skills.some((k) => mentionsOf(skills, k.name) > 0)) g.signals.add('citações');
    const entry = guessEntry(skills);
    out.push({
      key: g.key,
      name: guessName(skills, entry, g.name),
      label: g.label,
      providers: [...g.providers],
      remote: g.remote || '',
      commit: g.commit || '',
      signals: [...g.signals],
      entry,
      skills: skills
        .map(({ name, description, dir }) => ({ name, description, dir }))
        .sort((a, b) => a.name.localeCompare(b.name)),
    });
  }
  return out.sort((a, b) => b.skills.length - a.skills.length);
}

module.exports = { detectSystems };
