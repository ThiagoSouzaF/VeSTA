// Lists one folder of a project for the file tree: name, kind, size, mtime. Folders first, `.git` hidden.
const fs = require('node:fs');
const path = require('node:path');
const { resolveInside } = require('./paths.cjs');
const { UserError } = require('../app/errors.cjs');

const MAX_ENTRIES = 2000;
const HIDDEN = new Set(['.git']);
// Listed, but the tree never opens them on its own.
const HEAVY = new Set(['node_modules', 'dist', 'build', '.venv', 'venv', '__pycache__', 'target']);

const byKind = (a, b) =>
  a.type === b.type
    ? a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' })
    : a.type === 'dir'
      ? -1
      : 1;

async function listDir(root, rel) {
  const { abs, rel: clean, root: realRoot } = await resolveInside(root, rel || '');
  let dirents;
  try {
    dirents = await fs.promises.readdir(abs, { withFileTypes: true });
  } catch (e) {
    throw new UserError(e.code === 'ENOTDIR' ? 'Isto não é uma pasta' : 'Não foi possível abrir a pasta');
  }
  dirents = dirents.filter((d) => !HIDDEN.has(d.name));
  const total = dirents.length;
  // Kind first (links are followed only when they stay inside the project), sort and cut; only the kept ones are stat-ed.
  let entries = [];
  for (const d of dirents) {
    const childRel = clean ? clean + '/' + d.name : d.name;
    let type = d.isDirectory() ? 'dir' : 'file';
    let blocked = false;
    if (d.isSymbolicLink()) {
      try {
        const r = await resolveInside(realRoot, childRel);
        type = (await fs.promises.stat(r.abs)).isDirectory() ? 'dir' : 'file';
      } catch {
        blocked = true;
      }
    }
    entries.push({ name: d.name, path: childRel, type, size: 0, mtime: 0, ...(blocked && { blocked: true }) });
  }
  entries.sort(byKind);
  const truncated = entries.length > MAX_ENTRIES;
  if (truncated) entries = entries.slice(0, MAX_ENTRIES);
  for (const e of entries) {
    if (e.type === 'dir' && HEAVY.has(e.name)) e.heavy = true;
    if (e.blocked) continue;
    try {
      const st = await fs.promises.stat(path.join(abs, e.name));
      e.size = st.size;
      e.mtime = st.mtimeMs;
    } catch {}
  }
  return { path: clean, entries, truncated, total };
}

module.exports = { listDir, MAX_ENTRIES };
