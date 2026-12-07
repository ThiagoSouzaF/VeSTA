// The disposable copy a judge works in: everything but the installed packages, which are linked; removing it never
// touches the original folder.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs'),
  os = require('node:os'),
  path = require('node:path');
const { makeCopy, removeStale, removeDir, PREFIX } = require('../electron/util/judge-copy.cjs');

const made = [];
const tmp = () => made[made.push(fs.mkdtempSync(path.join(os.tmpdir(), 'vesta-judgecopy-'))) - 1];
test.after(() => made.forEach(removeDir));
function project() {
  const dir = tmp();
  const w = (rel, text) => {
    fs.mkdirSync(path.dirname(path.join(dir, rel)), { recursive: true });
    fs.writeFileSync(path.join(dir, rel), text);
  };
  w('src/app.js', 'original');
  w('.git/HEAD', 'ref: refs/heads/main\n');
  w('node_modules/pkg/index.js', 'pacote');
  w('web/node_modules/outro/index.js', 'outro');
  w('.cache/lixo.bin', 'x');
  // git keeps its objects read-only
  w('.git/objects/ab/cdef', 'obj');
  fs.chmodSync(path.join(dir, '.git/objects/ab/cdef'), 0o444);
  return dir;
}

test('a copy has the project and links its packages; what the judge changes there stays there', () => {
  const src = project();
  const root = tmp();
  const c = makeCopy(src, { tmpRoot: root });
  assert.ok(path.basename(c.dir).startsWith(PREFIX));
  assert.equal(fs.readFileSync(path.join(c.dir, 'src', 'app.js'), 'utf8'), 'original');
  assert.ok(fs.existsSync(path.join(c.dir, '.git', 'HEAD')), 'the history comes too');
  assert.equal(fs.existsSync(path.join(c.dir, '.cache')), false, 'caches stay out');
  assert.equal(fs.readFileSync(path.join(c.dir, 'node_modules', 'pkg', 'index.js'), 'utf8'), 'pacote');
  assert.ok(fs.lstatSync(path.join(c.dir, 'node_modules')).isSymbolicLink(), 'linked, not copied');
  assert.equal(c.links.length, 2, 'nested packages too');
  fs.writeFileSync(path.join(c.dir, 'src', 'app.js'), 'quebrado pelo juiz');
  fs.writeFileSync(path.join(c.dir, 'novo.txt'), 'x');
  assert.equal(fs.readFileSync(path.join(src, 'src', 'app.js'), 'utf8'), 'original');
  c.remove();
  assert.equal(fs.existsSync(c.dir), false);
  assert.equal(
    fs.readFileSync(path.join(src, 'node_modules', 'pkg', 'index.js'), 'utf8'),
    'pacote',
    'originals intact'
  );
  assert.equal(fs.readFileSync(path.join(src, 'web', 'node_modules', 'outro', 'index.js'), 'utf8'), 'outro');
});

test('too big to copy says so; copies left behind are removed later, the packages they link survive', () => {
  const src = project();
  assert.throws(() => makeCopy(src, { tmpRoot: tmp(), maxFiles: 1 }), /grande demais/);
  const root = tmp();
  const c = makeCopy(src, { tmpRoot: root });
  removeStale({ tmpRoot: root, now: Date.now() }); // recent: kept
  assert.ok(fs.existsSync(c.dir));
  removeStale({ tmpRoot: root, now: Date.now() + 7 * 3600000 });
  assert.equal(fs.existsSync(c.dir), false);
  assert.equal(fs.readFileSync(path.join(src, 'node_modules', 'pkg', 'index.js'), 'utf8'), 'pacote');
});
