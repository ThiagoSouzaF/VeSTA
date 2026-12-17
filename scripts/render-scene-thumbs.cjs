// Still pictures of the ready-made scenes (visual v3) for the Visual dialog: each electron/teams/scenes/<id>.html runs
// in a sandboxed frame (same CSP as the app, no network) in a headless Chromium, gets `init` with a sample team, and
// after `ready` the frame is captured and saved as assets/team-scenes/<id>.webp (480x270).
// Usage: node scripts/render-scene-thumbs.cjs [<id> ...]   (all presets when none is given)
// renderScene() is reusable: it returns { png, ready } or throws when the scene does not answer.
const fs = require('node:fs'),
  path = require('node:path');
const S = require('../electron/shared/team-scene.cjs');
const { CSP } = require('../electron/teams/scenes.cjs');

const root = path.join(__dirname, '..');
const SAMPLE = {
  members: [
    { id: 'lider', name: 'Líder', role: 'planeja, distribui e junta o trabalho', lead: true },
    { id: 'dev', name: 'Dev', role: 'implementa as tarefas' },
    { id: 'revisor', name: 'Revisor', role: 'revisa o código e devolve com o motivo' },
    { id: 'docs', name: 'Docs', role: 'escreve a documentação' },
  ],
};

// The host page: the scene in a sandboxed srcdoc frame, the bridge on window.__scene (ready, errors).
const host = (html) => `<!doctype html><meta charset="utf-8"><style>html,body{margin:0;background:#000}
iframe{position:fixed;inset:0;width:100vw;height:100vh;border:0}</style><body><script>
window.__scene = { ready: null };
addEventListener('message', (e) => { const f = document.querySelector('iframe');
  if (f && e.source === f.contentWindow && e.data && e.data.type === 'ready') window.__scene.ready = e.data; });
</script></body>`;

async function renderScene(browser, html, { team = SAMPLE, width = 1600, height = 900, settle = 1500, states } = {}) {
  const page = await browser.newPage({ viewport: { width, height } });
  const errors = [];
  page.on('request', (r) => !/^(data|blob|about):/.test(r.url()) && errors.push('rede: ' + r.url()));
  try {
    await page.setContent(host(html));
    const members = S.sceneMembers(team);
    await page.evaluate(
      ({ doc, members }) =>
        new Promise((done) => {
          const f = document.createElement('iframe');
          f.setAttribute('sandbox', 'allow-scripts');
          f.srcdoc = doc;
          f.onload = () => {
            f.contentWindow.postMessage({ type: 'init', members, reducedMotion: false }, '*');
            done();
          };
          document.body.appendChild(f);
        }),
      {
        doc: '<meta http-equiv="Content-Security-Policy" content="' + CSP.replace(/; sandbox.*$/, '') + '">' + html,
        members,
      }
    );
    await page.waitForFunction(() => window.__scene.ready, null, { timeout: 5000 });
    const ready = await page.evaluate(() => window.__scene.ready);
    if (states)
      await page.evaluate((states) => {
        const w = document.querySelector('iframe').contentWindow;
        for (const [id, state] of Object.entries(states)) w.postMessage({ type: 'state', id, state }, '*');
      }, states);
    await page.waitForTimeout(settle);
    if (errors.length) throw new Error(errors.join('; '));
    return { png: await page.screenshot({ type: 'png' }), ready };
  } finally {
    await page.close();
  }
}

module.exports = { renderScene, SAMPLE };

if (require.main === module)
  (async () => {
    const { chromium } = require('playwright');
    const sharp = require('sharp');
    const ids = process.argv.slice(2).length ? process.argv.slice(2) : S.PRESETS.map((p) => p.id);
    const out = path.join(root, 'assets', 'team-scenes');
    fs.mkdirSync(out, { recursive: true });
    const browser = await chromium.launch();
    try {
      for (const id of ids) {
        if (!S.presetOf(id)) throw new Error('estilo desconhecido: ' + id);
        const html = fs.readFileSync(path.join(root, 'electron', 'teams', 'scenes', id + '.html'), 'utf8');
        const { png } = await renderScene(browser, html, {
          states: { lider: 'talking', dev: 'working', revisor: 'idle', docs: 'working', voce: 'idle' },
        });
        const file = path.join(out, id + '.webp');
        await sharp(png).resize(480, 270).webp({ quality: 74 }).toFile(file);
        console.log(id + ': ' + path.relative(root, file) + ' (' + (fs.statSync(file).size / 1024).toFixed(1) + ' KB)');
      }
    } finally {
      await browser.close();
    }
  })().catch((e) => {
    console.error(e.message);
    process.exitCode = 1;
  });
