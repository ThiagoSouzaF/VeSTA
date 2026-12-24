// Monta o instalador do VeSTA em Rust: compila, reúne os recursos e gera `release/VeSTA-Setup-<versão>.exe` com o
// `latest.yml` que as cópias instaladas leem para se atualizar.
// Uso: node scripts/package.cjs [--skip-build] [--test <pasta>]
// Com `--test`, o instalador sai na pasta dada e usa outra chave e outro atalho: dá para rodar sem tocar no VeSTA daqui.
const { execFileSync } = require('node:child_process');
const crypto = require('node:crypto');
const fs = require('node:fs'),
  os = require('node:os'),
  path = require('node:path');
const root = path.join(__dirname, '..');
const rust = path.join(root, 'rust'),
  test = process.argv.includes('--test') && process.argv[process.argv.indexOf('--test') + 1],
  release = test ? path.resolve(test) : path.join(root, 'release');
const at = (...parts) => path.join(root, ...parts);
const run = (cmd, args, opts = {}) => execFileSync(cmd, args, { stdio: 'inherit', ...opts });

const version = /^version = "([^"]+)"/m.exec(fs.readFileSync(path.join(rust, 'Cargo.toml'), 'utf8'))[1];

/** O NSIS que o electron-builder já baixou, ou o instalado no computador. */
function findMakensis() {
  const cache = path.join(process.env.LOCALAPPDATA, 'electron-builder', 'Cache');
  const folders = [process.env.NSIS_HOME, path.join(process.env['ProgramFiles(x86)'] || '', 'NSIS')];
  if (fs.existsSync(cache))
    for (const name of fs.readdirSync(cache, { recursive: true }))
      if (path.basename(name) === 'makensis.exe') folders.push(path.dirname(path.join(cache, name)));
  // A pasta `Bin` tem uma cópia sem os includes.
  const home = folders.find((dir) => dir && fs.existsSync(path.join(dir, 'Include', 'MUI2.nsh')));
  if (!home) throw new Error('NSIS não encontrado. Instale-o ou aponte NSIS_HOME.');
  return path.join(home, 'makensis.exe');
}

function build() {
  // Com o CRT dentro do executável, o VeSTA roda sem o pacote do Visual C++.
  const env = { ...process.env, RUSTFLAGS: '-C target-feature=+crt-static' };
  run('cargo', ['build', '--release', '--locked', '-p', 'vesta-app'], { cwd: rust, env });
  run('npm.cmd', ['exec', '--', 'vite', 'build', '--config', 'vite.mobile.config.mjs'], { cwd: root, shell: true });
}

function targetDir() {
  const meta = execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1'], { cwd: rust });
  return JSON.parse(meta).target_directory;
}

function stage(dir) {
  const copy = (from, ...to) => fs.cpSync(from, path.join(dir, ...to), { recursive: true });
  copy(path.join(targetDir(), 'release', 'vesta.exe'), 'VeSTA.exe');
  copy(at('runtime', 'ai-memory.exe'), 'resources', 'ai-memory.exe');
  copy(at('runtime', 'LICENSE'), 'resources', 'AI-MEMORY-LICENSE');
  copy(path.join(rust, 'resources'), 'resources');
  copy(at('dist-mobile'), 'resources', 'mobile');
  copy(at('node_modules/mermaid/dist/mermaid.min.js'), 'resources', 'mermaid.min.js');
  copy(at('node_modules/mermaid/LICENSE'), 'resources', 'MERMAID-LICENSE');
}

function installer(dir, out) {
  const defines = {
    VERSION: version,
    VERSION_NUMBERS: version.split('-')[0],
    STAGE: dir,
    ICON: at('assets', 'vesta.ico'),
    OUT: out,
    ...(test && { ID: 'vesta-teste', SHORTCUT: 'VeSTA teste' }),
  };
  const args = Object.entries(defines).map(([key, value]) => `/D${key}=${value}`);
  run(findMakensis(), ['/V2', '/INPUTCHARSET', 'UTF8', ...args, path.join(rust, 'crates/app/installer/vesta.nsi')]);
}

function manifest(setup) {
  const bytes = fs.readFileSync(setup);
  const sha512 = crypto.createHash('sha512').update(bytes).digest('base64');
  const name = path.basename(setup);
  const lines = [
    `version: ${version}`,
    'files:',
    `  - url: ${name}`,
    `    sha512: ${sha512}`,
    `    size: ${bytes.length}`,
    `path: ${name}`,
    `sha512: ${sha512}`,
    `releaseDate: '${new Date().toISOString()}'`,
  ];
  fs.writeFileSync(path.join(release, 'latest.yml'), lines.join('\n') + '\n');
}

if (!process.argv.includes('--skip-build')) build();
fs.mkdirSync(release, { recursive: true });
const setup = path.join(release, `VeSTA-Setup-${version}.exe`);
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'vesta-package-'));
try {
  stage(dir);
  installer(dir, setup);
  manifest(setup);
} finally {
  fs.rmSync(dir, { recursive: true, force: true });
}
console.log(`${setup}: ${(fs.statSync(setup).size / 1048576).toFixed(1)} MB`);
