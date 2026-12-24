// A disposable copy of a project for whoever judges the work (the check of an agent, the judge of a Skill System):
// full access there (run, install, start the app, even break things) without touching the person's folder. Plain
// node, no app modules: the agents runner carries this file too (runner/files.cjs).
//   makeCopy(src) -> { dir, links, remove() }
// The heavy folders of installed packages (node_modules, .venv...) are not copied: the copy links to the original ones,
// so the project runs without installing again. remove() takes the links away first, so the originals are never
// followed into, then the copy.
const fs = require('node:fs'),
  os = require('node:os'),
  path = require('node:path');

const PREFIX = 'vesta-judge-';
const LINKED = new Set(['node_modules', '.venv', 'venv', '.pnpm-store']);
const SKIPPED = new Set(['.cache', '.turbo', '.parcel-cache']);
const MAX_BYTES = 2_000_000_000;
const MAX_FILES = 300_000;

// What would be copied, and the folders to link instead; throws when the project is too big to copy.
function plan(src, { maxBytes = MAX_BYTES, maxFiles = MAX_FILES } = {}) {
  const links = [];
  let bytes = 0,
    files = 0;
  (function walk(dir) {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const p = path.join(dir, e.name);
      if (e.isDirectory() && LINKED.has(e.name)) links.push(path.relative(src, p));
      else if (e.isDirectory() && SKIPPED.has(e.name)) continue;
      else if (e.isDirectory()) walk(p);
      else if (e.isFile()) {
        files++;
        bytes += fs.statSync(p).size;
        if (bytes > maxBytes || files > maxFiles)
          throw Object.assign(new Error('O projeto é grande demais para uma cópia descartável.'), { tooBig: true });
      }
    }
  })(src);
  return { links, bytes, files };
}

function unlinkTree(link) {
  try {
    const st = fs.lstatSync(link);
    if (st.isSymbolicLink()) {
      // A junction (Windows) or symlink: only the link goes, never what it points to.
      try {
        fs.unlinkSync(link);
      } catch {
        fs.rmdirSync(link);
      }
    }
  } catch {}
}

// rmSync stops at read-only files on Windows (git's objects): those are made writable and it tries again.
function removeDir(dir) {
  try {
    return fs.rmSync(dir, { recursive: true, force: true, maxRetries: 3 });
  } catch {}
  (function writable(d) {
    let entries = [];
    try {
      entries = fs.readdirSync(d, { withFileTypes: true });
    } catch {}
    for (const e of entries) {
      const p = path.join(d, e.name);
      if (e.isDirectory()) writable(p);
      else if (e.isFile())
        try {
          fs.chmodSync(p, 0o666);
        } catch {}
    }
  })(dir);
  fs.rmSync(dir, { recursive: true, force: true, maxRetries: 3 });
}

function makeCopy(src, { tmpRoot = os.tmpdir(), ...limits } = {}) {
  const from = path.resolve(src);
  const { links } = plan(from, limits);
  const dir = fs.mkdtempSync(path.join(tmpRoot, PREFIX));
  const skip = new Set(links.map((l) => path.join(from, l)));
  fs.cpSync(from, dir, {
    recursive: true,
    // Links of the project stay links; heavy folders and caches are left out.
    verbatimSymlinks: true,
    filter: (p) => !skip.has(p) && !SKIPPED.has(path.basename(p)),
  });
  const made = [];
  for (const rel of links) {
    const at = path.join(dir, rel);
    try {
      fs.mkdirSync(path.dirname(at), { recursive: true });
      fs.symlinkSync(path.join(from, rel), at, 'junction');
      made.push(at);
    } catch {}
  }
  return {
    dir,
    links: made,
    remove() {
      for (const at of made) unlinkTree(at);
      removeDir(dir);
    },
  };
}

// Copies left by a run that never ended (the app closed mid-way), older than `ms`.
function removeStale({ tmpRoot = os.tmpdir(), ms = 6 * 3600000, now = Date.now() } = {}) {
  let names = [];
  try {
    names = fs.readdirSync(tmpRoot).filter((n) => n.startsWith(PREFIX));
  } catch {}
  for (const n of names) {
    const dir = path.join(tmpRoot, n);
    try {
      if (now - fs.statSync(dir).mtimeMs < ms) continue;
      // Links first (they point at a person's packages), then the rest.
      (function unlinkAll(d) {
        for (const e of fs.readdirSync(d, { withFileTypes: true })) {
          const p = path.join(d, e.name);
          if (e.isSymbolicLink()) unlinkTree(p);
          else if (e.isDirectory()) unlinkAll(p);
        }
      })(dir);
      removeDir(dir);
    } catch {}
  }
}

module.exports = { makeCopy, removeStale, removeDir, plan, PREFIX };
