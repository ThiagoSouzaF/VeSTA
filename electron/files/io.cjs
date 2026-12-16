// Reads and writes one text file of a project. Reading detects binary files, UTF-8 / BOM and CRLF; writing keeps the
// file's own BOM, encoding and line endings, refuses when the file changed on disk since it was read, and is atomic
// (temp file in the same folder, then rename).
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const { resolveInside } = require('./paths.cjs');
const { UserError } = require('../app/errors.cjs');

const MAX_BYTES = 2 * 1024 * 1024;
const BOM = Buffer.from([0xef, 0xbb, 0xbf]);

const looksBinary = (buf) => buf.subarray(0, 8000).includes(0);

// Decodes a file buffer: UTF-8 (with or without BOM), else Latin-1. Text comes back with LF only.
function decode(buf) {
  const bom = buf.subarray(0, 3).equals(BOM);
  const body = bom ? buf.subarray(3) : buf;
  let encoding = 'utf8',
    raw;
  try {
    raw = new TextDecoder('utf-8', { fatal: true }).decode(body);
  } catch {
    encoding = 'latin1';
    raw = body.toString('latin1');
  }
  const crlf = (raw.match(/\r\n/g) || []).length;
  const lf = (raw.match(/\n/g) || []).length - crlf;
  const eol = crlf > lf ? 'crlf' : 'lf';
  return { text: raw.replace(/\r\n/g, '\n'), bom, encoding, eol };
}

function encode(text, { bom, encoding, eol }) {
  const body = eol === 'crlf' ? text.replace(/\r?\n/g, '\r\n') : text.replace(/\r\n/g, '\n');
  // Latin-1 cannot hold what was typed beyond it: then the file moves to UTF-8 rather than losing characters.
  const buf = Buffer.from(body, encoding === 'latin1' && /[^\u0000-\u00ff]/.test(body) ? 'utf8' : encoding);
  return bom ? Buffer.concat([BOM, buf]) : buf;
}

async function statFile(abs) {
  try {
    const st = await fs.promises.stat(abs);
    if (!st.isFile()) throw new UserError('Isto não é um arquivo');
    return st;
  } catch (e) {
    if (e instanceof UserError) throw e;
    if (e.code === 'ENOENT') return null;
    throw new UserError('Não foi possível abrir o arquivo');
  }
}

async function readFile(root, rel) {
  const { abs, rel: clean } = await resolveInside(root, rel);
  const st = await statFile(abs);
  if (!st) throw new UserError('O arquivo não existe mais');
  if (st.size > MAX_BYTES) throw new UserError('Arquivo grande demais para abrir aqui (limite de 2 MB)');
  const buf = await fs.promises.readFile(abs);
  if (looksBinary(buf)) throw new UserError('Este arquivo é binário e não pode ser aberto como texto');
  return { path: clean, ...decode(buf), mtime: st.mtimeMs, size: st.size };
}

// `mtime` is the one the renderer got when it read the file (null for a new file). A mismatch is a conflict, not an error.
async function writeFile(root, rel, text, mtime) {
  if (typeof text !== 'string') throw new UserError('Texto inválido');
  if (Buffer.byteLength(text) > MAX_BYTES) throw new UserError('Texto grande demais para salvar aqui (limite de 2 MB)');
  const { abs, rel: clean } = await resolveInside(root, rel);
  if (!clean) throw new UserError('Escolha um arquivo');
  const st = await statFile(abs);
  let format = { bom: false, encoding: 'utf8', eol: 'lf' };
  if (st) {
    if (mtime == null || st.mtimeMs !== mtime) return { ok: false, conflict: true, mtime: st.mtimeMs };
    if (st.size > MAX_BYTES) throw new UserError('Arquivo grande demais para salvar aqui (limite de 2 MB)');
    const { text: _t, ...found } = decode(await fs.promises.readFile(abs));
    format = found;
  } else if (mtime != null) {
    return { ok: false, conflict: true, mtime: 0 };
  } else {
    const dir = await fs.promises.stat(path.dirname(abs)).catch(() => null);
    if (!dir?.isDirectory()) throw new UserError('A pasta do arquivo não existe');
  }
  const tmp = path.join(
    path.dirname(abs),
    '.' + path.basename(abs) + '.' + crypto.randomBytes(4).toString('hex') + '.vesta-tmp'
  );
  try {
    await fs.promises.writeFile(tmp, encode(text, format));
    await fs.promises.rename(tmp, abs);
  } catch {
    await fs.promises.rm(tmp, { force: true }).catch(() => {});
    throw new UserError('Não foi possível salvar o arquivo');
  }
  const after = await fs.promises.stat(abs);
  return { ok: true, mtime: after.mtimeMs, size: after.size };
}

module.exports = { readFile, writeFile, decode, encode, MAX_BYTES };
