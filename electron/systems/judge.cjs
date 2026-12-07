// vesta-judge: the judge command of the Skill Systems VeSTA ships (100x's review.command). The system's own program
// starts it through sh, by the .bin shim (VeSTA's executable acting as Node), with the task in X100_* variables.
// It makes a disposable copy of the project (util/judge-copy.cjs), asks the AI VeSTA picked for the chat
// (VESTA_JUDGE: { provider, model, exe, args, timeoutMin }) with full access in that copy, and brings back only what
// a judge writes: the folder of its findings (the findings and the screenshots next to them). Plain Node: it runs
// from <systems>/.bin/judge with the runner files beside it (runtime.cjs).
const fs = require('node:fs'),
  os = require('node:os'),
  path = require('node:path');
const near = (file, inApp) =>
  require(fs.existsSync(path.join(__dirname, file)) ? path.join(__dirname, file) : path.join(__dirname, inApp));

function judgePrompt({ task, root, copyDir }) {
  return [
    'VeSTA, the desktop app that started you, put you in a disposable copy of the project with full access: run it, install, start it, open it in a browser, break things if that is how to judge. Nothing you change there reaches the owner, except the findings and screenshots the task below names. Never fix the work: judge it.',
    'The project folder of the task is this copy: ' + copyDir,
    '',
    task.split(root).join(copyDir),
  ].join('\n');
}

// -> exit code. deps (tests): { ask, makeCopy }
async function judge(env = process.env, { out = (s) => process.stdout.write(s + '\n'), ...deps } = {}) {
  const ask = deps.ask || near('vesta-agent.cjs', '../runner/vesta-agent.cjs').ask;
  const makeCopy = deps.makeCopy || near('judge-copy.cjs', '../util/judge-copy.cjs').makeCopy;
  const { X100_ROOT: root, X100_FINDINGS: findings, X100_TASK: task } = env;
  if (!root || !findings || !task) {
    out('vesta-judge: faltam X100_ROOT, X100_FINDINGS e X100_TASK (o programa do sistema os define).');
    return 2;
  }
  let ai = null;
  try {
    ai = JSON.parse(env.VESTA_JUDGE || '');
  } catch {}
  if (!ai?.exe) {
    out('vesta-judge: nenhuma IA de juiz. Use o sistema a partir de um chat do VeSTA.');
    return 2;
  }
  const copy = makeCopy(root);
  const scratch = fs.mkdtempSync(path.join(os.tmpdir(), 'vesta-judge-s'));
  try {
    const agent = { provider: ai.provider, model: ai.model || '', mode: 'edit' };
    const r = await ask(agent, ai, judgePrompt({ task, root, copyDir: copy.dir }), {
      cwd: copy.dir,
      timeoutMs: (Number(ai.timeoutMin) || 90) * 60000,
      scratch,
    });
    const from = path.join(copy.dir, path.relative(root, path.dirname(findings)));
    if (fs.existsSync(from)) fs.cpSync(from, path.dirname(findings), { recursive: true, force: true });
    // A judge that only answered: its answer is the findings.
    const wrote = fs.existsSync(findings) && fs.statSync(findings).size > 0;
    if (!wrote && r.text) {
      fs.mkdirSync(path.dirname(findings), { recursive: true });
      fs.writeFileSync(findings, r.text);
    }
    out(r.text || r.error || '');
    return r.error && !wrote && !r.text ? 1 : 0;
  } finally {
    fs.rmSync(scratch, { recursive: true, force: true });
    copy.remove();
  }
}

module.exports = { judge, judgePrompt };
if (require.main === module) judge().then((code) => (process.exitCode = code));
