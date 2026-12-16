// E2E (Electron offscreen, no real AI): the project file viewer/editor next to the conversation.
//   1. the Arquivos button and Ctrl+Shift+E open and close the panel (the state is remembered); a chat without a project
//      explains there is no folder
//   2. the tree: folders first, .git hidden, node_modules listed but closed, folders open on demand, filter by name
//   3. src/app.js opens with highlighted spans; edit + Ctrl+S writes the disk and keeps CRLF; Tab types two spaces
//   4. the file changed on disk before saving: a conflict warning, nothing overwritten, "Recarregar" takes the disk text
//   5. README.md preview; index.html preview in a sandboxed iframe (script did not run), "Permitir scripts" runs it
//      without allow-same-origin
//   6. a path outside the project is refused; the panel resizes (320..900, remembered)
//   7. when the AI finishes an answer that touched files, the tree and the open (unedited) file refresh
//   8. captures in Tinta and Papel
// Needs a fresh `npm run build`. Usage: node scripts/test-files-e2e.cjs  (VESTA_SHOTS=<dir> keeps the captures)
const assert = require('node:assert/strict');
const fs = require('node:fs'),
  path = require('node:path');
const { _electron: electron } = require('playwright');
const scratch = require('./test-scratch.cjs');
const { mainWindow } = require('./test-windows.cjs');

const root = path.join(__dirname, '..');
const data = scratch('files');
const evidence = process.env.VESTA_SHOTS || path.join(data, 'evidencias');
const projectDir = path.join(data, 'site');
fs.mkdirSync(evidence, { recursive: true });
const put = (rel, content) => {
  const p = path.join(projectDir, ...rel.split('/'));
  fs.mkdirSync(path.dirname(p), { recursive: true });
  fs.writeFileSync(p, content);
  return p;
};
const APP_JS =
  "const express = require('express');\r\nconst porta = 3000;\r\nfunction iniciar() {\r\n  return porta;\r\n}\r\n";
const appJs = put('src/app.js', APP_JS);
const utilJs = put('src/util.js', 'exports.soma = (a, b) => a + b;\n');
put('README.md', '# Site de contato\n\nUm projeto **de exemplo** com uma lista:\n\n- um\n- dois\n');
put('index.html', '<h1>Página</h1>\n<script>document.body.setAttribute("data-ran", "sim")</script>\n');
put('node_modules/dep/index.js', 'module.exports = 1;\n');
put('.git/HEAD', 'ref: refs/heads/main\n');
fs.writeFileSync(path.join(projectDir, 'dados.bin'), Buffer.from([1, 2, 0, 3, 0, 0]));
const now = Date.now();
const chat = (id, title, projectId) => ({
  id,
  title,
  provider: 'claude',
  model: '',
  projectId,
  mode: 'edit',
  messages: [
    { id: 'u1', role: 'user', text: 'Ajuste o app', createdAt: now },
    { id: 'a1', role: 'assistant', text: 'Pronto.', status: 'done', createdAt: now },
  ],
  sessionId: 'sessao-' + id,
  createdAt: now,
  updatedAt: now,
  memory: false,
});
fs.writeFileSync(
  path.join(data, 'vesta.json'),
  JSON.stringify({
    version: 5,
    settings: { memoryEnabled: false, capture: false, memoryTools: false, theme: 'ink', mascot: false },
    projects: [{ id: 'p1', name: 'Site', path: projectDir, createdAt: now }],
    chats: [chat('c1', 'Site de contato', 'p1'), chat('c2', 'Ideias soltas', null)],
    memories: [],
  })
);

let failed = 0;
const step = async (name, fn) => {
  try {
    await fn();
    console.log('ok - ' + name);
  } catch (e) {
    failed++;
    console.log('FAIL - ' + name + ': ' + e.message.replace(/\s+/g, ' ').slice(0, 600));
  }
};

(async () => {
  const app = await electron.launch({
    executablePath: require('electron'),
    args: [root],
    env: { ...process.env, VESTA_DATA_DIR: data, VESTA_NO_UPDATE: '1', VESTA_NO_USAGE_REFRESH: '1' },
  });
  try {
    const page = await mainWindow(app);
    await page.setViewportSize({ width: 1500, height: 920 });
    await page.waitForSelector('.loading', { state: 'detached' });
    await page.evaluate(() => {
      localStorage.removeItem('vesta.files.open');
      localStorage.removeItem('vesta.files.width');
    });
    // The fake AI answers at once; "mexa" makes it touch files in the working folder first.
    await app.evaluate(
      (_, electronDir) => {
        const req = (f) => process.mainModule.require(electronDir + '/' + f);
        const fsx = process.mainModule.require('node:fs'),
          pathx = process.mainModule.require('node:path');
        const main = req('main.cjs'),
          drivers = req('ai/drivers.cjs');
        main.ctx.integrations.claude = { installed: true, exe: 'fake-claude.exe' };
        drivers.start = (provider, spec, c) => {
          const done = {};
          setTimeout(() => {
            if (/mexa/.test(c.prompt)) {
              fsx.writeFileSync(pathx.join(c.cwd, 'criado-pela-ia.txt'), 'oi\n');
              fsx.writeFileSync(pathx.join(c.cwd, 'src', 'util.js'), 'exports.soma = (a, b) => a + b + 0;\n');
            }
            c.parse.accept({ type: 'assistant', message: { content: [{ type: 'text', text: 'Feito.' }] } });
            c.parse.accept({ type: 'result', result: 'Feito.', num_turns: 1 });
            done.resolve({ code: 0, stderr: '' });
          }, 700);
          return { done: new Promise((r) => (done.resolve = r)), stop() {} };
        };
      },
      path.join(root, 'electron').split(String.fromCharCode(92)).join('/')
    );
    const shot = async (name) => {
      await page.waitForTimeout(400);
      await page.screenshot({ path: path.join(evidence, 'arquivos-' + name + '.png') });
    };
    const panel = page.getByTestId('files-panel');
    const openChat = async (title) => {
      if (!(await page.locator('.conversation-drawer').count()))
        await page.locator('nav .nav-item', { hasText: 'Conversas' }).click();
      await page.locator('.chat-list-item', { hasText: title }).first().click();
      await page.locator('.chat-heading h2', { hasText: title }).waitFor();
    };
    const row = (p) => panel.locator('.ft-row[data-path="' + p + '"]');
    const openFile = async (p) => {
      await row(p).click();
      await panel
        .locator('.fv-name')
        .filter({ hasText: p.split('/').pop() })
        .waitFor();
      await page.waitForFunction(
        () => !document.querySelector('.fv-note') || !/Abrindo/.test(document.querySelector('.fv-note').textContent)
      );
    };

    await step('the Arquivos button and Ctrl+Shift+E open and close the panel; the state is remembered', async () => {
      await openChat('Site de contato');
      assert.equal(await panel.count(), 0, 'closed at first');
      await page.getByTestId('files-toggle').click();
      await panel.waitFor();
      assert.equal(await page.getByTestId('files-toggle').getAttribute('aria-pressed'), 'true');
      await page.keyboard.press('Control+Shift+E');
      await panel.waitFor({ state: 'detached' });
      await page.keyboard.press('Control+Shift+E');
      await panel.waitFor();
      assert.equal(await page.evaluate(() => localStorage.getItem('vesta.files.open')), '1');
      await page.reload();
      await page.waitForSelector('.loading', { state: 'detached' });
      await openChat('Site de contato');
      await panel.waitFor();
    });

    await step('a chat without a project explains there is no folder', async () => {
      await openChat('Ideias soltas');
      await panel.getByTestId('files-no-project').waitFor();
      assert.match(await panel.innerText(), /não tem uma pasta de projeto/);
      assert.equal(await panel.locator('.ft-row').count(), 0);
      await openChat('Site de contato');
      await row('README.md').waitFor();
    });

    await step(
      'the tree: folders first, .git hidden, node_modules closed, folders open on demand, filter',
      async () => {
        const names = await panel.locator('.ft-row .ft-name').allInnerTexts();
        assert.deepEqual(names, ['node_modules', 'src', 'dados.bin', 'index.html', 'README.md']);
        assert.equal(await row('node_modules').getAttribute('aria-expanded'), 'false');
        assert.equal(await panel.locator('.ft-row[data-path^="node_modules/"]').count(), 0, 'not opened by itself');
        await row('src').click();
        await row('src/app.js').waitFor();
        assert.equal(await row('src').getAttribute('aria-expanded'), 'true');
        await panel.getByLabel('Filtrar arquivos por nome').fill('util');
        assert.deepEqual(await panel.locator('.ft-row .ft-name').allInnerTexts(), ['util.js']);
        await panel.getByLabel('Filtrar arquivos por nome').fill('');
        await row('src/util.js').waitFor();
        await row('src').click();
        assert.equal(await row('src/app.js').count(), 0, 'folded');
        await row('src').click();
      }
    );

    await step('app.js opens highlighted; edit, Tab and Ctrl+S write the disk and keep CRLF', async () => {
      await openFile('src/app.js');
      assert.ok((await panel.locator('.code-pre .hljs-keyword').count()) > 0, 'hljs spans');
      assert.match(await panel.locator('.code-gutter').innerText(), /^1\n2\n3\n4\n5\n6$/);
      await shot('1-codigo-tinta');
      assert.equal(await panel.locator('.code-input').count(), 0, 'read-only until Editar');
      await panel.getByRole('button', { name: 'Editar' }).click();
      const ta = panel.locator('.code-input');
      await ta.waitFor();
      await ta.fill(
        "const express = require('express');\nconst porta = 8080;\nfunction iniciar() {\n  return porta;\n}\n"
      );
      assert.equal(await panel.locator('.fv-dirty').innerText(), 'não salvo');
      await ta.press('Control+End');
      await ta.press('Tab');
      assert.match(await ta.inputValue(), /\n {2}$/, 'Tab types two spaces');
      await ta.press('Backspace');
      await ta.press('Backspace');
      await shot('2-editando');
      await ta.press('Control+s');
      await panel.locator('.fv-dirty').waitFor({ state: 'detached' });
      const disk = fs.readFileSync(appJs, 'utf8');
      assert.match(disk, /porta = 8080;\r\n/);
      assert.ok(!/[^\r]\n/.test(disk), 'every line ending is still CRLF');
      assert.equal(disk.split('\r\n').length, 6);
      await panel.getByRole('button', { name: 'Sair da edição' }).click();
      await panel.locator('.code-input').waitFor({ state: 'detached' });
    });

    await step(
      'the file changed on disk before saving: conflict warning, nothing overwritten, Recarregar',
      async () => {
        await panel.getByRole('button', { name: 'Editar' }).click();
        await panel.locator('.code-input').fill('minha versão\n');
        const external = 'mudou lá fora\r\n';
        fs.writeFileSync(appJs, external);
        const later = new Date(Date.now() + 10000);
        fs.utimesSync(appJs, later, later);
        await panel.locator('.code-input').press('Control+s');
        const warn = panel.getByRole('alert');
        await warn.waitFor();
        assert.match(await warn.innerText(), /mudou no disco/);
        assert.equal(fs.readFileSync(appJs, 'utf8'), external, 'the disk was not overwritten');
        await shot('3-conflito');
        await warn.getByRole('button', { name: 'Recarregar' }).click();
        await warn.waitFor({ state: 'detached' });
        assert.equal(await panel.locator('.code-input').inputValue(), 'mudou lá fora\n');
        await panel.getByRole('button', { name: 'Sair da edição' }).click();
      }
    );

    await step('README.md preview renders the Markdown', async () => {
      await openFile('README.md');
      await panel.getByRole('tab', { name: 'Prévia' }).click();
      const prev = panel.getByTestId('preview-markdown');
      assert.equal(await prev.locator('h1').innerText(), 'Site de contato');
      assert.equal(await prev.locator('li').count(), 2);
      assert.equal(await panel.getByRole('button', { name: 'Editar' }).count(), 0, 'edit lives on the Código tab');
      await shot('4-previa-md');
    });

    await step(
      'index.html preview: sandbox without scripts; Permitir scripts runs it, never allow-same-origin',
      async () => {
        await openFile('index.html');
        await panel.getByRole('tab', { name: 'Prévia' }).click();
        const iframe = panel.getByTestId('preview-html');
        await iframe.waitFor();
        assert.equal(await iframe.getAttribute('sandbox'), '', 'empty sandbox: no scripts');
        const srcdoc = await iframe.getAttribute('srcdoc');
        assert.match(srcdoc, /Content-Security-Policy[^>]*default-src 'none'/);
        assert.ok(!/script-src/.test(srcdoc));
        let frame = await (await iframe.elementHandle()).contentFrame();
        await frame.waitForSelector('h1');
        assert.equal(
          await frame.evaluate(() => document.body.getAttribute('data-ran')),
          null,
          'the script did not run'
        );
        assert.match(await panel.innerText(), /Arquivos relativos/);
        await shot('5-previa-html');
        await panel.getByRole('button', { name: 'Permitir scripts' }).click();
        await page.waitForFunction(() =>
          document.querySelector('[data-testid=preview-html]')?.getAttribute('src')?.startsWith('vesta-preview://')
        );
        const sandbox = await iframe.getAttribute('sandbox');
        assert.equal(sandbox, 'allow-scripts');
        assert.ok(!sandbox.includes('allow-same-origin'));
        assert.equal(await iframe.getAttribute('srcdoc'), null, 'scripts load from vesta-preview://, not srcdoc');
        frame = await (await iframe.elementHandle()).contentFrame();
        await frame.waitForSelector('h1');
        await page.waitForTimeout(300);
        assert.equal(await frame.evaluate(() => document.body.getAttribute('data-ran')), 'sim', 'the script ran');
        const reach = await frame.evaluate(() => {
          try {
            return 'reached ' + window.parent.document.title + localStorage.length;
          } catch (e) {
            return e.name;
          }
        });
        assert.equal(reach, 'SecurityError', 'opaque origin: no way into the app or its storage');
        await panel.getByRole('button', { name: 'Bloquear scripts' }).click();
      }
    );

    await step('a path outside the project is refused by the main process', async () => {
      const call = (method, args) =>
        page.evaluate(
          async ({ method, args }) => {
            try {
              await window.vesta.call(method, args);
              return 'ok';
            } catch (e) {
              return e.message;
            }
          },
          { method, args }
        );
      assert.match(await call('fileRead', { chatId: 'c1', path: '..\\..\\x' }), /Caminho recusado/);
      assert.match(await call('fileRead', { chatId: 'c1', path: 'C:\\Windows\\win.ini' }), /Caminho recusado/);
      assert.match(
        await call('fileWrite', { chatId: 'c1', path: '../fora.txt', text: 'x', mtime: null }),
        /Caminho recusado/
      );
      assert.match(await call('filesList', { chatId: 'c1', dir: '..' }), /Caminho recusado/);
      assert.match(await call('fileRead', { chatId: 'c2', path: 'a.txt' }), /não tem uma pasta de projeto/);
      assert.match(await call('fileRead', { chatId: 'c1', path: 'dados.bin' }), /binário/);
      assert.ok(!fs.existsSync(path.join(data, 'fora.txt')));
    });

    await step('the panel resizes by dragging the divider (320..900) and remembers it', async () => {
      const width = async () => Math.round((await panel.boundingBox()).width);
      const before = await width();
      assert.equal(before, 560);
      const box = await page.getByTestId('files-split').boundingBox();
      const y = box.y + box.height / 2;
      await page.mouse.move(box.x + 3, y);
      await page.mouse.down();
      await page.mouse.move(box.x - 117, y, { steps: 6 });
      await page.mouse.up();
      assert.ok(Math.abs((await width()) - 680) <= 6, 'wider by the drag: ' + (await width()));
      assert.ok(Math.abs(Number(await page.evaluate(() => localStorage.getItem('vesta.files.width'))) - 680) <= 6);
      const split = page.getByTestId('files-split');
      for (let i = 0; i < 40; i++) await split.press('ArrowLeft');
      assert.equal(await split.getAttribute('aria-valuenow'), '900', 'clamped to 900');
      assert.ok((await width()) >= 700, 'wide, within the room the conversation leaves: ' + (await width()));
      for (let i = 0; i < 40; i++) await split.press('ArrowRight');
      assert.equal(await split.getAttribute('aria-valuenow'), '320', 'clamped to 320');
      assert.equal(await width(), 320);
      for (let i = 0; i < 10; i++) await split.press('ArrowLeft');
      await page.setViewportSize({ width: 1100, height: 760 });
      const conv = await page.locator('.conversation').boundingBox();
      assert.ok(conv.width >= 360, 'the conversation keeps its room at 1100px: ' + conv.width);
      await shot('6-1100px');
      await page.setViewportSize({ width: 1500, height: 920 });
    });

    await step('when the AI finishes touching files, the tree and the open file refresh', async () => {
      await panel.getByRole('button', { name: 'Fechar arquivos' }).click();
      await page.getByTestId('files-toggle').click();
      await panel.waitFor();
      await row('src').click();
      await openFile('src/util.js');
      assert.match(await panel.locator('.code-pre').innerText(), /a \+ b;/);
      assert.equal(await row('criado-pela-ia.txt').count(), 0);
      await page.evaluate(() => window.vesta.call('send', { chatId: 'c1', text: 'mexa nos arquivos' }));
      await row('criado-pela-ia.txt').waitFor({ timeout: 20000 });
      await page.waitForFunction(
        () => /a \+ b \+ 0/.test(document.querySelector('.code-pre')?.textContent || ''),
        null,
        {
          timeout: 20000,
        }
      );
      assert.match(fs.readFileSync(utilJs, 'utf8'), /\+ 0;/);
    });

    await step('captures in Tinta and Papel', async () => {
      await openFile('src/util.js');
      await shot('7-tinta');
      await page.evaluate(() => window.vesta.call('saveSettings', { theme: 'paper' }));
      await page.waitForFunction(() => document.documentElement.dataset.theme === 'paper');
      await shot('8-papel');
      await openFile('src/util.js');
      await panel.getByRole('button', { name: 'Editar' }).click();
      await panel.locator('.code-input').fill('exports.soma = (a, b) => a + b; // editado\n');
      await shot('9-papel-editando');
      await panel.getByRole('button', { name: 'Descartar' }).click();
      await panel.locator('.code-input').waitFor({ state: 'detached' });
    });
  } finally {
    await app.close().catch(() => {});
  }
  if (failed) {
    console.log(failed + ' step(s) failed');
    process.exitCode = 1;
  } else console.log('all steps passed');
})();
