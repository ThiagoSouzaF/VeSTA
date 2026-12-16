// Project file viewer: path confinement, folder listing, reading/writing, the IPC methods and src/lib/files.js.
const { test } = require('node:test'),
  assert = require('node:assert/strict');
const fs = require('node:fs'),
  path = require('node:path'),
  os = require('node:os');
const { resolveInside } = require('../electron/files/paths.cjs');
const { listDir, MAX_ENTRIES } = require('../electron/files/tree.cjs');
const { readFile, writeFile, MAX_BYTES } = require('../electron/files/io.cjs');
const { fileMethods } = require('../electron/files/methods.cjs');
const preview = require('../electron/files/preview.cjs');
const lib = () => import('../src/lib/files.js');

const tmp = () => fs.mkdtempSync(path.join(os.tmpdir(), 'vesta-files-'));
const rm = (...dirs) => dirs.forEach((d) => fs.rmSync(d, { recursive: true, force: true }));
const put = (root, rel, data) => {
  const p = path.join(root, ...rel.split('/'));
  fs.mkdirSync(path.dirname(p), { recursive: true });
  fs.writeFileSync(p, data);
  return p;
};
const refused = (p) => assert.rejects(p, { name: 'UserError', message: /Caminho recusado|pasta do projeto/ });

test('paths: a relative path resolves inside the root, with either separator', async () => {
  const root = tmp();
  put(root, 'src/app.js', 'x');
  const r = await resolveInside(root, 'src\\app.js');
  assert.equal(r.rel, 'src/app.js');
  assert.equal(r.abs, path.join(fs.realpathSync(root), 'src', 'app.js'));
  assert.equal((await resolveInside(root, '')).rel, '');
  assert.equal((await resolveInside(root, './src//app.js')).rel, 'src/app.js');
  assert.equal((await resolveInside(root, 'novo/arquivo.txt')).rel, 'novo/arquivo.txt', 'a file to be created');
  rm(root);
});

test('paths: absolute, drive, .., reserved names and bad characters are refused', async () => {
  const root = tmp();
  for (const bad of [
    'C:\\Windows\\win.ini',
    'D:foo',
    '/etc/passwd',
    '\\\\server\\share\\x',
    path.join(root, 'a.txt'),
    '..',
    '../x',
    'a/../../x',
    'a\\..\\..\\x',
    'src/CON',
    'nul.txt',
    'aux',
    'COM1.log',
    'LPT9',
    'a:b',
    'a?.txt',
    'x.',
    'x ',
    'a\u0000b',
    42,
    null,
  ])
    await refused(resolveInside(root, bad));
  await assert.rejects(resolveInside(path.join(root, 'nope'), 'a'), /não está disponível/);
  rm(root);
});

test('paths: a junction (or symlink) that leaves the root is refused', async () => {
  const root = tmp(),
    outside = tmp();
  put(outside, 'segredo.txt', 'x');
  fs.symlinkSync(outside, path.join(root, 'atalho'), 'junction');
  await refused(resolveInside(root, 'atalho'));
  await refused(resolveInside(root, 'atalho/segredo.txt'));
  await refused(resolveInside(root, 'atalho/novo.txt'));
  // a link that stays inside is fine
  put(root, 'real/a.txt', 'ok');
  fs.symlinkSync(path.join(root, 'real'), path.join(root, 'dentro'), 'junction');
  assert.ok((await resolveInside(root, 'dentro/a.txt')).abs.endsWith('a.txt'));
  rm(root, outside);
});

test('tree: folders first, sorted by name, .git hidden, heavy folders flagged, links out of the root blocked', async () => {
  const root = tmp(),
    outside = tmp();
  put(root, 'b.txt', 'bb');
  put(root, 'A.md', 'a');
  put(root, 'z/inner.js', '1');
  put(root, '.git/HEAD', 'ref');
  put(root, 'node_modules/x/index.js', '1');
  fs.mkdirSync(path.join(root, 'a-pasta'));
  fs.symlinkSync(outside, path.join(root, 'fora'), 'junction');
  const t = await listDir(root, '');
  const names = t.entries.map((e) => e.name);
  assert.ok(!names.includes('.git'));
  assert.deepEqual(
    names.filter((n) => n !== 'fora'),
    ['a-pasta', 'node_modules', 'z', 'A.md', 'b.txt']
  );
  const dirs = t.entries.filter((e) => e.type === 'dir').length;
  assert.ok(
    t.entries.slice(0, dirs).every((e) => e.type === 'dir'),
    'folders come first'
  );
  assert.equal(t.entries.find((e) => e.name === 'node_modules').heavy, true);
  assert.equal(t.entries.find((e) => e.name === 'b.txt').size, 2);
  assert.ok(t.entries.find((e) => e.name === 'b.txt').mtime > 0);
  assert.equal(t.entries.find((e) => e.name === 'fora').blocked, true);
  const sub = await listDir(root, 'z');
  assert.deepEqual(
    sub.entries.map((e) => e.path),
    ['z/inner.js']
  );
  await assert.rejects(listDir(root, 'b.txt'), /não é uma pasta/);
  await refused(listDir(root, '..'));
  rm(root, outside);
});

test('tree: a folder with more than 2000 entries is cut and says so', async () => {
  const root = tmp();
  for (let i = 0; i < MAX_ENTRIES + 5; i++)
    fs.writeFileSync(path.join(root, 'f' + String(i).padStart(5, '0') + '.txt'), '');
  const t = await listDir(root, '');
  assert.equal(t.entries.length, MAX_ENTRIES);
  assert.equal(t.truncated, true);
  assert.equal(t.total, MAX_ENTRIES + 5);
  rm(root);
});

test('read: text, BOM, CRLF and Latin-1 are detected; binary and big files are refused', async () => {
  const root = tmp();
  put(root, 'a.txt', 'olá\nmundo\n');
  const a = await readFile(root, 'a.txt');
  assert.deepEqual([a.text, a.bom, a.eol, a.encoding], ['olá\nmundo\n', false, 'lf', 'utf8']);
  assert.equal(a.size, Buffer.byteLength('olá\nmundo\n'));
  put(root, 'bom.txt', Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), Buffer.from('oi\r\nlá\r\n')]));
  const b = await readFile(root, 'bom.txt');
  assert.deepEqual([b.text, b.bom, b.eol], ['oi\nlá\n', true, 'crlf']);
  put(root, 'latin.txt', Buffer.from([0x63, 0x61, 0x66, 0xe9, 0x0a]));
  const l = await readFile(root, 'latin.txt');
  assert.deepEqual([l.text, l.encoding], ['café\n', 'latin1']);
  put(root, 'bin.dat', Buffer.from([1, 2, 0, 3]));
  await assert.rejects(readFile(root, 'bin.dat'), /binário/);
  put(root, 'big.txt', Buffer.alloc(MAX_BYTES + 1, 97));
  await assert.rejects(readFile(root, 'big.txt'), /2 MB/);
  put(root, 'limit.txt', Buffer.alloc(MAX_BYTES, 97));
  assert.equal((await readFile(root, 'limit.txt')).size, MAX_BYTES);
  await assert.rejects(readFile(root, 'nada.txt'), /não existe/);
  await assert.rejects(readFile(root, ''), /não é um arquivo/);
  await refused(readFile(root, '../a.txt'));
  rm(root);
});

test('write: keeps BOM and CRLF, is atomic (no temp file left), and creates new files', async () => {
  const root = tmp();
  const p = put(root, 'win.txt', Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), Buffer.from('um\r\ndois\r\n')]));
  const r = await readFile(root, 'win.txt');
  const w = await writeFile(root, 'win.txt', 'um\nTRÊS\nquatro\n', r.mtime);
  assert.equal(w.ok, true);
  const disk = fs.readFileSync(p);
  assert.deepEqual([...disk.subarray(0, 3)], [0xef, 0xbb, 0xbf]);
  assert.equal(disk.subarray(3).toString('utf8'), 'um\r\nTRÊS\r\nquatro\r\n');
  assert.deepEqual(fs.readdirSync(root), ['win.txt'], 'no temp file left');
  assert.equal(w.mtime, fs.statSync(p).mtimeMs);
  // LF files stay LF
  put(root, 'lf.txt', 'a\nb\n');
  const l = await readFile(root, 'lf.txt');
  await writeFile(root, 'lf.txt', 'a\nc\n', l.mtime);
  assert.equal(fs.readFileSync(path.join(root, 'lf.txt'), 'utf8'), 'a\nc\n');
  // a new file, in an existing folder
  fs.mkdirSync(path.join(root, 'sub'));
  const n = await writeFile(root, 'sub/novo.md', '# oi\n', null);
  assert.equal(n.ok, true);
  assert.equal(fs.readFileSync(path.join(root, 'sub', 'novo.md'), 'utf8'), '# oi\n');
  await assert.rejects(writeFile(root, 'nao/existe/x.txt', 'x', null), /pasta do arquivo não existe/);
  await assert.rejects(writeFile(root, 'sub', 'x', 1), /não é um arquivo/);
  rm(root);
});

test('write: a file that changed on disk is a conflict and stays untouched; outside the root is refused', async () => {
  const root = tmp(),
    outside = tmp();
  const p = put(root, 'a.txt', 'um\n');
  const r = await readFile(root, 'a.txt');
  fs.writeFileSync(p, 'mudou fora\n');
  fs.utimesSync(p, new Date(r.mtime + 5000), new Date(r.mtime + 5000));
  const c = await writeFile(root, 'a.txt', 'meu\n', r.mtime);
  assert.equal(c.ok, false);
  assert.equal(c.conflict, true);
  assert.ok(c.mtime > r.mtime);
  assert.equal(fs.readFileSync(p, 'utf8'), 'mudou fora\n');
  // creating a file that already exists, and a file that disappeared
  assert.equal((await writeFile(root, 'a.txt', 'x', null)).conflict, true);
  assert.equal((await writeFile(root, 'sumiu.txt', 'x', 123)).conflict, true);
  await refused(writeFile(root, '../fora.txt', 'x', null));
  await refused(writeFile(root, path.join(outside, 'x.txt'), 'x', null));
  fs.symlinkSync(outside, path.join(root, 'atalho'), 'junction');
  await refused(writeFile(root, 'atalho/x.txt', 'x', null));
  assert.deepEqual(fs.readdirSync(outside), []);
  await assert.rejects(writeFile(root, 'a.txt', 'x'.repeat(MAX_BYTES + 1), 1), /2 MB/);
  rm(root, outside);
});

test('methods: the root comes from the chat, never from the renderer; a chat without project has no folder', async () => {
  const root = tmp(),
    other = tmp();
  put(root, 'a.txt', 'oi\n');
  put(other, 'b.txt', 'não é meu\n');
  const chats = [{ id: 'c1', projectId: 'p1' }, { id: 'c2' }, { id: 'c3', projectId: 'p1', workdir: other }];
  const m = fileMethods({ store: { state: { chats } }, workdir: (c) => c.workdir || root });
  const l = await m.filesList({ chatId: 'c1', dir: '', root: other });
  assert.deepEqual(
    l.entries.map((e) => e.name),
    ['a.txt'],
    'a root sent by the renderer is ignored'
  );
  const read = await m.fileRead({ chatId: 'c1', path: 'a.txt' });
  assert.equal(read.text, 'oi\n');
  const wr = await m.fileWrite({ chatId: 'c1', path: 'a.txt', text: 'novo\n', mtime: read.mtime });
  assert.equal(wr.ok, true);
  assert.equal(fs.readFileSync(path.join(root, 'a.txt'), 'utf8'), 'novo\n');
  assert.deepEqual(
    (await m.filesList({ chatId: 'c3' })).entries.map((e) => e.name),
    ['b.txt'],
    'a team worktree'
  );
  const none = await m.filesList({ chatId: 'c2' });
  assert.equal(none.noProject, true);
  assert.deepEqual(none.entries, []);
  await assert.rejects(m.fileRead({ chatId: 'c2', path: 'a.txt' }), /não tem uma pasta de projeto/);
  await assert.rejects(m.fileWrite({ chatId: 'c2', path: 'a.txt', text: 'x' }), /não tem uma pasta de projeto/);
  await assert.rejects(m.filesList({ chatId: 'nada' }), /Conversa não encontrada/);
  await refused(m.fileRead({ chatId: 'c1', path: '..\\..\\x' }));
  rm(root, other);
});

test('the phone does not get the file methods', () => {
  const text = fs.readFileSync(path.join(__dirname, '..', 'electron', 'remote', 'allowlist.cjs'), 'utf8');
  assert.ok(!/filesList|fileRead|fileWrite/.test(text));
});

test('lib/files: extension -> language, preview kind, icon kind', async () => {
  const f = await lib();
  const cases = {
    'a.js': 'javascript',
    'a.jsx': 'javascript',
    'a.ts': 'typescript',
    'a.tsx': 'typescript',
    'a.json': 'json',
    'a.css': 'css',
    'a.scss': 'scss',
    'a.html': 'xml',
    'a.svg': 'xml',
    'a.xml': 'xml',
    'a.md': 'markdown',
    'a.py': 'python',
    'a.go': 'go',
    'a.java': 'java',
    'a.c': 'c',
    'a.cpp': 'cpp',
    'a.cs': 'csharp',
    'a.rs': 'rust',
    'a.sh': 'bash',
    'a.ps1': 'powershell',
    'a.yml': 'yaml',
    'a.toml': 'ini',
    'a.ini': 'ini',
    'a.sql': 'sql',
    Dockerfile: 'dockerfile',
    'a.php': 'php',
    'a.rb': 'ruby',
    'a.kt': 'kotlin',
    'a.swift': 'swift',
    'a.lua': 'lua',
    'a.diff': 'diff',
    'SRC/APP.JS': 'javascript',
    'src\\x.go': 'go',
  };
  for (const [name, lang] of Object.entries(cases)) assert.equal(f.languageOf(name), lang, name);
  for (const none of ['a.txt', 'LICENSE', '.gitignore', 'a.zip', 'js']) assert.equal(f.languageOf(none), null, none);
  assert.equal(f.previewKind('README.md'), 'markdown');
  assert.equal(f.previewKind('x.HTML'), 'html');
  assert.equal(f.previewKind('x.htm'), 'html');
  assert.equal(f.previewKind('x.js'), null);
  assert.equal(f.fileKind('src', 'dir'), 'folder');
  assert.equal(f.fileKind('a.png'), 'image');
  assert.equal(f.fileKind('a.json'), 'config');
  assert.equal(f.fileKind('a.md'), 'doc');
  assert.equal(f.fileKind('a.py'), 'code');
  assert.equal(f.fileKind('a.bin'), 'file');
  assert.equal(f.formatSize(500), '500 B');
  assert.equal(f.formatSize(2048), '2.0 KB');
  assert.equal(f.formatSize(3 * 1024 * 1024), '3.0 MB');
});

test('lib/files: highlighting produces hljs spans and never lets file text through as markup', async () => {
  const f = await lib();
  assert.match(f.highlightCode('const a = 1;', 'javascript'), /<span class="hljs-keyword">const<\/span>/);
  assert.match(f.highlightCode('def f(): pass', 'python'), /hljs-keyword/);
  const evil = '<img src=x onerror=alert(1)>"&';
  for (const lang of [null, 'javascript', 'xml', 'markdown', 'nao-existe']) {
    const out = f.highlightCode(evil, lang);
    assert.ok(!out.includes('<img'), 'no raw tag for ' + lang);
    assert.ok(!/<(?!\/?span\b)/.test(out), 'only span tags in ' + lang + ': ' + out);
  }
  assert.equal(f.escapeHtml('<a href="x">&\'</a>'), '&lt;a href=&quot;x&quot;&gt;&amp;&#39;&lt;/a&gt;');
});

test('lib/files: the HTML preview document and sandbox', async () => {
  const f = await lib();
  const off = f.previewCsp(false),
    on = f.previewCsp(true);
  assert.match(off, /default-src 'none'/);
  assert.match(off, /img-src data:/);
  assert.match(off, /style-src 'unsafe-inline'/);
  assert.ok(!off.includes('script-src'));
  assert.match(on, /script-src 'unsafe-inline'/);
  assert.ok(!on.includes('http'), 'nothing is allowed from the network');
  assert.equal(f.previewSandbox(false), '');
  assert.equal(f.previewSandbox(true), 'allow-scripts');
  assert.ok(!f.previewSandbox(true).includes('allow-same-origin'));
  const doc = f.previewDocument('<h1>oi</h1>', false);
  assert.ok(doc.startsWith('<!doctype html><meta http-equiv="Content-Security-Policy"'));
  assert.ok(doc.endsWith('<h1>oi</h1>'));
});

test('preview scheme: parks documents by token, keeps the last few, serves nothing else', async () => {
  const store = preview.createPreviewStore();
  const first = store.add('<h1>oi</h1>');
  assert.match(first, /^[0-9a-f]{24}$/);
  assert.equal(store.url(first), 'vesta-preview://p/' + first);
  let handler;
  preview.handleScheme({ handle: (_scheme, fn) => (handler = fn) }, store);
  const res = await handler({ url: store.url(first) });
  assert.equal(res.status, 200);
  assert.equal(await res.text(), '<h1>oi</h1>');
  assert.match(res.headers.get('content-type'), /^text\/html/);
  assert.equal((await handler({ url: 'vesta-preview://p/' + 'f'.repeat(24) })).status, 404);
  assert.equal((await handler({ url: 'vesta-preview://x/' + first })).status, 404, 'only the p host');
  for (let i = 0; i < 10; i++) store.add('doc ' + i);
  assert.equal(store.get(first), null, 'old documents are dropped');
  const m = fileMethods({ store: { state: { chats: [] } }, workdir: () => '' });
  const { url } = m.filePreview({ html: '<p>x</p>' });
  assert.match(url, /^vesta-preview:\/\/p\/[0-9a-f]+$/);
  assert.throws(() => m.filePreview({ html: 5 }), /Documento inválido/);
});
