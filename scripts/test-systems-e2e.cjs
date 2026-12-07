// E2E (Electron offscreen, no real AI): Skill Systems.
//   1. Skills → Sistemas: what the AIs already have, grouped (a clone linked into ~/.claude/skills, a family of names)
//   2. bringing a found system in: the preview, the trust a system with scripts needs, the card
//   3. a folder picked in the dialog becomes a system; off and on; removed
// Needs a fresh `npm run build`. Usage: node scripts/test-systems-e2e.cjs
// The AIs' folders are fake (CLAUDE_CONFIG_DIR, CODEX_HOME inside the scratch dir): nothing of the person's is read.
const assert = require('node:assert/strict');
const fs = require('node:fs'),
  path = require('node:path');
const { _electron: electron } = require('playwright');
const scratch = require('./test-scratch.cjs');
const { mainWindow } = require('./test-windows.cjs');

const root = path.join(__dirname, '..');
const data = scratch('systems');
const evidence = path.join(data, 'evidencias');
const claudeHome = path.join(data, 'claude-home');
const codexHome = path.join(data, 'codex-home');
fs.mkdirSync(evidence, { recursive: true });

const skill = (name, body = '') =>
  '---\nname: ' + name + '\ndescription: ' + name + ' do sistema de teste\n---\n# ' + name + '\n' + body + '\n';
function write(file, text) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
}
// A clone of a system (a git checkout read from its files) linked into ~/.claude/skills, as installers do.
const clone = path.join(data, 'clones', 'kit-entrega');
write(path.join(clone, '.git', 'HEAD'), 'ref: refs/heads/main\n');
write(path.join(clone, '.git', 'refs', 'heads', 'main'), 'd'.repeat(40) + '\n');
write(path.join(clone, '.git', 'config'), '[remote "origin"]\n\turl = https://github.com/exemplo/kit-entrega.git\n');
write(path.join(clone, 'skills', 'entrega', 'SKILL.md'), skill('entrega', 'Planeje e chame /entrega-juiz no fim.'));
write(path.join(clone, 'skills', 'entrega', 'scripts', 'check.mjs'), 'console.log(1)\n');
write(path.join(clone, 'skills', 'entrega-juiz', 'SKILL.md'), skill('entrega-juiz', 'Julgue sem dó.'));
fs.mkdirSync(path.join(claudeHome, 'skills'), { recursive: true });
for (const n of ['entrega', 'entrega-juiz'])
  fs.symlinkSync(path.join(clone, 'skills', n), path.join(claudeHome, 'skills', n), 'junction');
// A family of names in Codex's folder, and a lone skill that is not a system.
for (const n of ['revisar', 'revisar-ui', 'revisar-api', 'sozinha'])
  write(
    path.join(codexHome, 'skills', n, 'SKILL.md'),
    skill(n, n === 'revisar' ? 'Use /revisar-ui e /revisar-api.' : '')
  );
// A folder picked in the dialog.
const picked = path.join(data, 'pasta-sistema');
write(path.join(picked, 'pesquisa', 'SKILL.md'), skill('pesquisa', 'Comece aqui e use /pesquisa-fontes.'));
write(path.join(picked, 'pesquisa-fontes', 'SKILL.md'), skill('pesquisa-fontes'));

let failed = 0;
const step = async (name, fn) => {
  try {
    await fn();
    console.log('ok - ' + name);
  } catch (e) {
    failed++;
    console.log('FAIL - ' + name + ': ' + e.message.replace(/\s+/g, ' ').slice(0, 500));
  }
};

(async () => {
  const app = await electron.launch({
    executablePath: require('electron'),
    args: [root],
    env: {
      ...process.env,
      VESTA_DATA_DIR: data,
      VESTA_NO_UPDATE: '1',
      VESTA_NO_USAGE_REFRESH: '1',
      CLAUDE_CONFIG_DIR: claudeHome,
      CODEX_HOME: codexHome,
    },
  });
  try {
    const page = await mainWindow(app);
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.waitForSelector('.loading', { state: 'detached' });
    const state = () => page.evaluate(async () => (await window.vesta.call('bootstrap')).state);
    const shot = async (name) => {
      await page.waitForTimeout(700);
      await page.screenshot({ path: path.join(evidence, name + '.png') });
    };
    const tab = page.locator('.skills-tabs [data-tab="systems"]');

    await step('Sistemas: the systems the AIs already have, grouped; a lone skill is not one', async () => {
      await page.locator('.rail-item').filter({ hasText: 'Skills' }).click();
      await tab.click();
      await page.locator('[data-found]').first().waitFor();
      const kit = page.locator('[data-found="entrega"]');
      assert.match(await kit.innerText(), /mesmo repositório[\s\S]*uma chama a outra[\s\S]*\/entrega, \/entrega-juiz/);
      assert.match(await kit.innerText(), /Claude · https:\/\/github\.com\/exemplo\/kit-entrega/);
      const fam = page.locator('[data-found="revisar"]');
      assert.match(await fam.innerText(), /nomes em família[\s\S]*3 skills/);
      assert.equal(await page.locator('[data-found="sozinha"]').count(), 0);
      await shot('1-sistemas-encontrados');
    });

    await step('bringing a found system in: preview, trust for its scripts, then the card', async () => {
      await page.locator('[data-found="entrega"]').getByRole('button', { name: 'Trazer como sistema' }).click();
      const preview = page.locator('[data-system-preview]');
      await preview.waitFor();
      assert.equal(await preview.getByLabel('Nome do sistema').inputValue(), 'entrega');
      assert.equal(await preview.getByLabel('Skill de entrada').inputValue(), 'entrega');
      assert.match(await preview.innerText(), /@ddddddd[\s\S]*scripts/);
      const install = preview.getByRole('button', { name: 'Instalar sistema' });
      assert.equal(await install.isDisabled(), true, 'scripts: needs trust first');
      await shot('2-previa-confianca');
      await preview.locator('.system-trust input').check();
      await install.click();
      const card = page.locator('.system-card[data-system="entrega"]');
      await card.waitFor();
      assert.match(await card.innerText(), /2 skills[\s\S]*começa por \/entrega[\s\S]*traz scripts/);
      const s = (await state()).systems.find((x) => x.id === 'entrega');
      assert.deepEqual([s.origin.commit, s.trusted.commit, s.tools], ['d'.repeat(40), 'd'.repeat(40), true]);
      assert.ok(fs.existsSync(path.join(data, 'systems', 'entrega', 'skills', 'entrega', 'scripts', 'check.mjs')));
      assert.match(await page.locator('[data-found="entrega"]').innerText(), /Já está no VeSTA/i);
      assert.equal(
        (await state()).skills.list.some((k) => k.name === 'entrega'),
        false,
        'not in the library one by one'
      );
    });

    await step('a folder picked in the dialog becomes a system; off and on; removed', async () => {
      await app.evaluate(
        ({}, { dir, electronDir }) => {
          const main = process.mainModule.require(electronDir + '/main.cjs');
          main.ctx.dialog.showOpenDialog = async () => ({ canceled: false, filePaths: [dir] });
        },
        { dir: picked, electronDir: path.join(root, 'electron').split(String.fromCharCode(92)).join('/') }
      );
      await page.getByRole('button', { name: 'Escolher pasta' }).click();
      const preview = page.locator('[data-system-preview]');
      await preview.waitFor();
      assert.equal(await preview.locator('.system-trust').count(), 0, 'no scripts, no trust question');
      await preview.getByLabel('Nome do sistema').fill('Pesquisa Profunda');
      await preview.getByRole('button', { name: 'Instalar sistema' }).click();
      const card = page.locator('.system-card[data-system="pesquisa-profunda"]');
      await card.waitFor();
      await card.getByRole('switch').click();
      await page.locator('.system-card.off[data-system="pesquisa-profunda"]').waitFor();
      await card.getByRole('button', { name: 'Ver skills' }).click();
      assert.match(await card.innerText(), /\/pesquisa-fontes/);
      await shot('3-sistemas-no-vesta');
      await card.getByRole('button', { name: 'Remover o sistema Pesquisa Profunda' }).click();
      await card.waitFor({ state: 'detached' });
      assert.equal(fs.existsSync(path.join(data, 'systems', 'pesquisa-profunda')), false);
    });

    await step(
      '100x comes with VeSTA; in a common chat: budget, the brief once, the stage, stopped over budget',
      async () => {
        // No real AI: the first turn plans, the second spends past the budget (and would go on).
        await app.evaluate(
          ({}, { electronDir }) => {
            const req = (f) => process.mainModule.require(electronDir + '/' + f);
            const main = req('main.cjs'),
              drivers = req('ai/drivers.cjs');
            main.ctx.integrations.claude = { installed: true, exe: 'fake-claude.exe', models: [] };
            main.ctx.integrations.codex = { installed: true, exe: 'fake-codex.exe', models: [] };
            globalThis.__turns = [];
            drivers.start = (provider, spec, ctx) => {
              const n = globalThis.__turns.push({ prompt: ctx.prompt, env: ctx.env, args: spec.args });
              const done = {};
              const end = () => done.resolve({ code: 0, stderr: '' });
              const text =
                n === 1 ? 'Etapa: Planejar o núcleo\nComecei pelo que não pode quebrar.' : 'Etapa: Construir\n';
              setTimeout(() => {
                ctx.parse.accept({ type: 'system', subtype: 'init', session_id: 'sessao-1' });
                ctx.parse.accept({ type: 'assistant', message: { content: [{ type: 'text', text }] } });
                const usage =
                  n === 1
                    ? { input_tokens: 1200, output_tokens: 800 }
                    : { input_tokens: 400000, output_tokens: 200000 };
                ctx.parse.accept({ type: 'result', result: text, num_turns: 1, usage, total_cost_usd: 0 });
                if (n === 1) end();
              }, 900);
              return { done: new Promise((r) => (done.resolve = r)), stop: end };
            };
          },
          { electronDir: path.join(root, 'electron').split(String.fromCharCode(92)).join('/') }
        );
        const card = page.locator('.system-card[data-system="100x"]');
        assert.match(
          await card.innerText(),
          /Vem com o VeSTA · DeadInternetStudios\/100x-engineer-skill @c14a9a6[\s\S]*13 skills/
        );
        await card.getByRole('button', { name: 'Usar num chat' }).click();
        const bar = page.locator('[data-system-bar]');
        await bar.waitFor();
        // The fake AI answers like Claude (the judge is then the other vendor, Codex).
        await page.evaluate(async () => {
          const st = (await window.vesta.call('bootstrap')).state;
          await window.vesta.call('switchProvider', { id: st.chats[0].id, provider: 'claude' });
        });
        await page.locator('.composer').getByText('Claude', { exact: false }).first().waitFor();
        assert.match(await bar.innerText(), /100x Engineer[\s\S]*Aguardando o objetivo[\s\S]*0 de 60 min/);
        // A smaller budget from the composer's picker.
        await page.locator('.system-picker .mode-chip').click();
        await page
          .locator('.system-menu')
          .getByRole('menuitemradio', { name: /100x Engineer/ })
          .click();
        await page.getByLabel('Mil tokens de orçamento').fill('500');
        await page.locator('[data-system-budget]').getByRole('button', { name: 'Ativar' }).click();
        await page.waitForFunction(() =>
          /de 500 mil tokens/.test(document.querySelector('[data-system-bar]')?.innerText || '')
        );
        await shot('4-sistema-no-chat');
        const composer = page.getByRole('textbox').last();
        await composer.fill('Um placar de vôlei para a quadra do prédio');
        await composer.press('Enter');
        await page.waitForFunction(() =>
          /Etapa: Planejar o núcleo/.test(document.querySelector('[data-system-bar]')?.innerText || '')
        );
        const first = (await app.evaluate(() => globalThis.__turns))[0];
        assert.match(
          first.prompt,
          /<sistema nome="100x Engineer">[\s\S]*<skill-de-entrada nome="100x">[\s\S]*Mensagem do usuário:\nUm placar/
        );
        const pathKey = Object.keys(first.env).find((k) => k.toUpperCase() === 'PATH');
        assert.ok(
          first.env[pathKey].startsWith(path.join(data, 'systems', '.bin', '100x')),
          'its commands first on PATH'
        );
        assert.equal(first.env.X100_HOME, path.join(data, 'systems', '100x', 'home'));
        assert.equal(JSON.parse(first.env.VESTA_JUDGE).provider, 'codex', 'the judge is the other vendor');
        assert.ok(first.args.includes(path.join(data, 'systems', '100x')), 'the system folder is readable');
        assert.ok(fs.existsSync(path.join(data, 'systems', '.bin', '100x', '100x.cmd')));
        await shot('5-etapa');
        await composer.fill('Pode seguir');
        await composer.press('Enter');
        await page.locator('[data-system-bar].over').waitFor({ timeout: 15000 });
        assert.match(await bar.innerText(), /Os tokens do orçamento do sistema acabaram/);
        const second = (await app.evaluate(() => globalThis.__turns))[1];
        assert.doesNotMatch(second.prompt, /<sistema/, 'the brief goes once per session');
        await shot('6-orcamento-acabou');
        await bar.getByRole('button', { name: 'Desligar' }).click();
        await bar.waitFor({ state: 'detached' });
      }
    );
  } finally {
    await app.close().catch(() => {});
  }
  console.log('evidências: ' + evidence);
  if (failed) {
    console.log(failed + ' passo(s) falharam');
    process.exitCode = 1;
  } else console.log('Sistemas E2E: tudo certo');
})();
