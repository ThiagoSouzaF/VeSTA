// Skill Systems: skills that only make sense together (one origin, one way of working, skills that call each other),
// kept apart from the library so they never fill the catalog one by one. One folder per system under
// <userData>/systems:
//   <id>/system.json          { id, name, description, origin, entry, skills[], tools, adapter, enabled, trusted,
//                               createdAt, updatedAt, uses, lastUsedAt }
//   <id>/skills/<name>/**     each skill whole: SKILL.md and its supporting files
//   <id>/repo/**              the programs a system brings, only for the ones VeSTA ships with an adapter
//   <id>/home/**              where those programs keep their settings (never the person's own folders)
// origin { kind: 'vesta' | 'github' | 'folder' | 'native', label, url, repo, commit, path, license }
// skills [{ name, description, tokens, files }]; entry: the skill that starts the system (a chat receives it whole).
// tools: the system brings scripts or programs; trusted { commit, at }: the person trusted that exact origin.
const fs = require('node:fs'),
  path = require('node:path');
const { UserError } = require('../app/errors.cjs');
const { writeAtomic } = require('../util/sys.cjs');
const F = require('../skills/format.cjs');
const { safeRel } = require('../skills/library.cjs');

const ID = /^[a-z0-9][a-z0-9-]{0,63}$/;
const MAX_SKILLS = 40;
const MAX_FILES = 600;
const MAX_BYTES = 8_000_000;

// A name the person sees -> the folder and the "/sistema <id>" of the chat.
const idOf = (name) =>
  String(name || '')
    .normalize('NFD')
    .replace(/[̀-ͯ]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 64);

function writeFiles(dir, files) {
  for (const f of files || []) {
    const rel = safeRel(f.path);
    if (!rel) continue;
    const file = path.join(dir, rel);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, f.text ?? f.data);
  }
}

function createSystemLibrary(root) {
  let cache = null;
  const dirOf = (id) => path.join(root, id);
  function load() {
    let entries = [];
    try {
      entries = fs.readdirSync(root, { withFileTypes: true }).filter((e) => e.isDirectory() && ID.test(e.name));
    } catch {}
    const out = [];
    for (const e of entries)
      try {
        const meta = JSON.parse(fs.readFileSync(path.join(root, e.name, 'system.json'), 'utf8'));
        if (meta.id === e.name) out.push(meta);
      } catch {}
    return out.sort((a, b) => a.name.localeCompare(b.name));
  }
  const list = () => (cache ||= load());
  const get = (id) => list().find((s) => s.id === id) || null;
  const must = (id) => {
    const s = get(id);
    if (!s) throw new UserError('Sistema não encontrado: ' + id);
    return s;
  };
  const save = (meta) => {
    writeAtomic(path.join(dirOf(meta.id), 'system.json'), JSON.stringify(meta, null, 2));
    cache = null;
    return meta;
  };
  const skillDir = (id, name) => {
    const s = must(id);
    if (!s.skills.some((k) => k.name === name)) throw new UserError('O sistema ' + s.name + ' não tem a skill ' + name);
    return path.join(dirOf(id), 'skills', name);
  };

  return {
    root,
    list,
    get,
    dir: (id) => dirOf(must(id).id),
    skillDir,
    // The SKILL.md of one of its skills.
    readSkill: (id, name) => fs.readFileSync(path.join(skillDir(id, name), 'SKILL.md'), 'utf8'),
    // pkg = { name, description, origin, entry, skills: [{ name, text, files: [{ path, text }] }], tools, adapter,
    //         trusted, repo: [{ path, data }] | null }. replace keeps on/off and the use count.
    install(pkg, { replace = false } = {}) {
      const id = idOf(pkg.id || pkg.name);
      if (!ID.test(id)) throw new UserError('Dê um nome ao sistema (letras e números)');
      const skills = (pkg.skills || []).filter((k) => F.NAME.test(k.name || ''));
      if (skills.length < 1) throw new UserError('Um sistema precisa de ao menos uma skill');
      if (skills.length > MAX_SKILLS) throw new UserError('Skills demais para um sistema (máximo ' + MAX_SKILLS + ')');
      if (new Set(skills.map((k) => k.name)).size !== skills.length)
        throw new UserError('Duas skills com o mesmo nome no sistema');
      const files = skills.reduce((n, k) => n + 1 + (k.files || []).length, 0) + (pkg.repo || []).length;
      const bytes = [
        ...skills.flatMap((k) => [k.text, ...(k.files || []).map((f) => f.text)]),
        ...(pkg.repo || []).map((f) => f.data),
      ].reduce((n, t) => n + Buffer.byteLength(t || ''), 0);
      if (files > MAX_FILES || bytes > MAX_BYTES) throw new UserError('O sistema é grande demais para o VeSTA guardar');
      const entry = skills.some((k) => k.name === pkg.entry) ? pkg.entry : skills[0].name;
      const old = get(id);
      if (old && !replace)
        throw new UserError('Já existe um sistema "' + old.name + '". Remova ou atualize o existente.');
      const dir = dirOf(id),
        tmp = dir + '.novo';
      fs.rmSync(tmp, { recursive: true, force: true });
      for (const k of skills) {
        const d = path.join(tmp, 'skills', k.name);
        fs.mkdirSync(d, { recursive: true });
        fs.writeFileSync(path.join(d, 'SKILL.md'), k.text);
        writeFiles(d, k.files);
      }
      if (pkg.repo?.length) writeFiles(path.join(tmp, 'repo'), pkg.repo);
      // The programs' own settings survive an update.
      if (old && fs.existsSync(path.join(dir, 'home')))
        fs.cpSync(path.join(dir, 'home'), path.join(tmp, 'home'), { recursive: true });
      const now = Date.now();
      const meta = {
        id,
        name: String(pkg.name || id).slice(0, 80),
        description: String(
          pkg.description || F.parseSkill(skills.find((k) => k.name === entry).text).data.description || ''
        ).slice(0, 600),
        origin: {
          kind: pkg.origin?.kind || 'folder',
          label: String(pkg.origin?.label || '').slice(0, 160),
          url: pkg.origin?.url || '',
          repo: pkg.origin?.repo || '',
          commit: pkg.origin?.commit || '',
          path: pkg.origin?.path || '',
          license: pkg.origin?.license || '',
        },
        entry,
        skills: skills.map((k) => ({
          name: k.name,
          description: String(F.parseSkill(k.text).data.description || '').slice(0, 300),
          tokens: F.tokens(k.text),
          files: (k.files || []).length,
        })),
        tools: !!pkg.tools,
        adapter: pkg.adapter || null,
        trusted: pkg.trusted || null,
        enabled: old ? old.enabled : true,
        createdAt: old?.createdAt || now,
        updatedAt: now,
        uses: old?.uses || 0,
        lastUsedAt: old?.lastUsedAt || 0,
      };
      fs.mkdirSync(tmp, { recursive: true });
      fs.writeFileSync(path.join(tmp, 'system.json'), JSON.stringify(meta, null, 2));
      fs.rmSync(dir, { recursive: true, force: true });
      fs.renameSync(tmp, dir);
      cache = null;
      return meta;
    },
    update(id, patch = {}) {
      const meta = { ...must(id) };
      if (patch.enabled !== undefined) meta.enabled = !!patch.enabled;
      if (patch.entry !== undefined) {
        if (!meta.skills.some((k) => k.name === patch.entry)) throw new UserError('Essa skill não é do sistema');
        meta.entry = patch.entry;
      }
      meta.updatedAt = Date.now();
      return save(meta);
    },
    used(id) {
      const meta = get(id);
      if (meta) save({ ...meta, uses: (meta.uses || 0) + 1, lastUsedAt: Date.now() });
    },
    remove(id) {
      must(id);
      fs.rmSync(dirOf(id), { recursive: true, force: true });
      cache = null;
    },
  };
}

module.exports = { createSystemLibrary, idOf, ID };
