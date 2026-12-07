// Check (no app window, no real AI): the 100x system VeSTA ships runs for real.
//   1. the shipped system goes into a systems folder (its skills, its repo, its settings in its own home)
//   2. its real command line, through the 100x.cmd shim with VeSTA's executable acting as Node: --version, init
//   3. a judge round: `100x review-run` calls vesta-judge (the sh shim) with the chat's environment; the judge AI
//      (a node script that answers like `claude -p`) works in a disposable copy; the findings come back; the copy goes
// Needs Git for Windows (100x runs its judge command with sh). Usage: node scripts/test-systems-100x.cjs
const assert = require('node:assert/strict');
const fs = require('node:fs'),
  os = require('node:os'),
  path = require('node:path');
const { spawnSync } = require('node:child_process');
const scratch = require('./test-scratch.cjs');
const { createSystemLibrary } = require('../electron/systems/library.cjs');
const R = require('../electron/systems/runtime.cjs');
const { childEnv } = require('../electron/app/privacy.cjs');

const data = scratch('systems-100x');
const root = path.join(data, 'systems');
const project = path.join(data, 'projeto');
const fakeLog = path.join(data, 'juiz.jsonl');
const fakeAi = path.join(data, 'juiz-falso.cjs');
fs.writeFileSync(
  fakeAi,
  `const fs = require('fs'), path = require('path');
let input = '';
process.stdin.on('data', (d) => (input += d)).on('end', () => {
  const m = /Write your findings to (.+?)\\. That is/.exec(input);
  fs.appendFileSync(${JSON.stringify(fakeLog)}, JSON.stringify({ cwd: process.cwd(), args: process.argv.slice(2), target: m && m[1] }) + '\\n');
  if (m) {
    fs.mkdirSync(path.dirname(m[1]), { recursive: true });
    fs.writeFileSync(m[1], '- major: sem testes\\n\\n## Verdict\\nReady to ship: no\\n');
  }
  console.log(JSON.stringify({ type: 'result', result: '1 major. Ready to ship: no', usage: {} }));
});
`
);

let failed = 0;
const step = (name, fn) => {
  try {
    fn();
    console.log('ok - ' + name);
  } catch (e) {
    failed++;
    console.log('FAIL - ' + name + ': ' + e.message.replace(/\s+/g, ' ').slice(0, 600));
  }
};
const lib = createSystemLibrary(root);
let env;
const x100 = (...args) => {
  const r = spawnSync('cmd.exe', ['/d', '/s', '/c', '100x ' + args.join(' ')], { cwd: project, env, encoding: 'utf8' });
  return { code: r.status, out: (r.stdout || '') + (r.stderr || '') };
};

step('the shipped system goes in: skills, repo, settings in its own home', () => {
  const done = R.seedBundled(lib, {});
  assert.deepEqual(done, { '100x': 1 });
  const s = lib.get('100x');
  assert.equal(s.entry, '100x');
  assert.equal(s.origin.commit, 'c14a9a6d9400f3e09e4595332f3e416475c60837');
  assert.ok(s.skills.some((k) => k.name === '100x-judge'));
  R.writeShims(root, lib.list(), { exe: require('electron') });
  const cfg = JSON.parse(fs.readFileSync(path.join(root, '100x', 'home', 'config.json'), 'utf8'));
  assert.deepEqual([cfg.review.command, cfg.watchdog.mode], ['vesta-judge', 'off']);
  assert.equal(R.seedBundled(lib, done), null, 'the same version is not installed again');
});

step('its real command line through the shim: --version and init', () => {
  fs.mkdirSync(project, { recursive: true });
  fs.writeFileSync(path.join(project, 'README.md'), '# demo\n');
  const git = (...a) => spawnSync('git', ['-c', 'user.email=t@t', '-c', 'user.name=t', ...a], { cwd: project });
  git('init', '-q');
  git('add', '.');
  git('commit', '-qm', 'init');
  env = childEnv({ VESTA_DATA_DIR: data });
  delete env.ELECTRON_RUN_AS_NODE;
  R.chatEnv(root, lib.get('100x'), env, { provider: 'claude', model: '', exe: process.execPath, args: [fakeAi] });
  assert.match(x100('--version').out, /^0\.1\.6/);
  const init = x100('init');
  assert.equal(init.code, 0, init.out);
  assert.ok(fs.existsSync(path.join(project, '.100x', 'project.md')));
  assert.match(x100('config', 'print').out, /"command": "vesta-judge"/);
});

step('a judge round: vesta-judge in a disposable copy, findings back, copy removed', () => {
  assert.match(x100('review-call').out, /review-run/);
  const start = x100('review-run');
  assert.equal(start.code, 0, start.out);
  let status = '';
  for (let i = 0; i < 60; i++) {
    status = x100('review-run', '--status').out;
    if (!/running/i.test(status)) break;
    spawnSync(process.execPath, ['-e', 'setTimeout(()=>{},1000)']);
  }
  assert.match(
    status,
    /exited with code 0/,
    status + '\n' + fs.readFileSync(path.join(project, '.100x', 'review', 'run.log'), 'utf8')
  );
  const call = JSON.parse(fs.readFileSync(fakeLog, 'utf8').trim().split('\n')[0]);
  assert.match(path.basename(call.cwd), /^vesta-judge-/, 'the judge works in a copy');
  assert.ok(call.args.includes('bypassPermissions'), 'with full access there');
  assert.equal(fs.existsSync(call.cwd), false, 'the copy is gone');
  assert.match(fs.readFileSync(path.join(project, '.100x', 'review', 'findings.md'), 'utf8'), /## Verdict/);
});

if (failed) {
  console.log(failed + ' passo(s) falharam; pasta: ' + data);
  process.exitCode = 1;
} else {
  require('../electron/util/judge-copy.cjs').removeDir(data);
  console.log('100x no VeSTA: tudo certo');
}
