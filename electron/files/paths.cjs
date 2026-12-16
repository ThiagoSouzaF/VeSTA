// Resolves a path the renderer sent (always relative to a project root) into an absolute path that is guaranteed to
// stay inside that root. Pure of app state: only fs and path. Refusals throw UserError (message in Portuguese).
const fs = require('node:fs');
const path = require('node:path');
const { UserError } = require('../app/errors.cjs');

const RESERVED = /^(con|prn|aux|nul|com[1-9]|lpt[1-9])(\..*)?$/i;
const BAD_CHARS = /[<>:"|?*\u0000-\u001f]/;
const win = process.platform === 'win32';
const norm = (p) => (win ? p.toLowerCase() : p);

const refuse = (why) => new UserError('Caminho recusado: ' + why);

// Lexical checks on the relative path; returns its segments (empty for the root itself).
function segmentsOf(rel) {
  if (typeof rel !== 'string') throw refuse('caminho inválido');
  if (rel.length > 1000) throw refuse('caminho longo demais');
  if (/^[a-zA-Z]:/.test(rel) || /^[\\/]/.test(rel) || path.isAbsolute(rel))
    throw refuse('só caminhos relativos ao projeto');
  const parts = rel.split(/[\\/]+/).filter((s) => s !== '' && s !== '.');
  for (const seg of parts) {
    if (seg === '..') throw refuse('sai da pasta do projeto');
    if (BAD_CHARS.test(seg)) throw refuse('nome com caractere inválido');
    if (/[. ]$/.test(seg)) throw refuse('nome inválido no Windows');
    if (RESERVED.test(seg)) throw refuse('nome reservado do Windows');
  }
  return parts;
}

const inside = (root, abs) => {
  const r = path.relative(norm(root), norm(abs));
  return r === '' || (!r.startsWith('..') && !path.isAbsolute(r));
};

// Real path of the deepest existing ancestor of `abs` plus the not-yet-existing tail (a file about to be created).
async function realWithTail(abs) {
  const tail = [];
  let cur = abs;
  for (;;) {
    try {
      return path.join(await fs.promises.realpath(cur), ...tail.reverse());
    } catch (e) {
      if (e.code !== 'ENOENT' && e.code !== 'ENOTDIR') throw refuse('caminho indisponível');
      const up = path.dirname(cur);
      if (up === cur) throw refuse('caminho indisponível');
      tail.push(path.basename(cur));
      cur = up;
    }
  }
}

// Absolute path of `rel` inside `root` (rel '' is the root). Symlinks and junctions that leave the root are refused.
async function resolveInside(root, rel) {
  const parts = segmentsOf(rel);
  let realRoot;
  try {
    realRoot = await fs.promises.realpath(root);
  } catch {
    throw new UserError('A pasta do projeto não está disponível');
  }
  const abs = path.join(realRoot, ...parts);
  if (!inside(realRoot, abs)) throw refuse('sai da pasta do projeto');
  if (!inside(realRoot, await realWithTail(abs))) throw refuse('o caminho sai da pasta do projeto por um atalho');
  return { abs, rel: parts.join('/'), root: realRoot };
}

module.exports = { resolveInside, segmentsOf };
