// Refaz as fixtures `electron.zip` e `electron.vesta` com o próprio código de backup do app Electron, só com dados
// inventados. Uso, na raiz do repositório: node rust/crates/backup/tests/fixtures/gerar.cjs
const fs = require('node:fs'),
  os = require('node:os'),
  path = require('node:path');
const { execFileSync } = require('node:child_process');
const B = require('../../../../../electron/backup/archive.cjs');

const T0 = Date.UTC(2026, 9, 29, 14, 5);
const tmp = () => fs.mkdtempSync(path.join(os.tmpdir(), 'vesta-fixture-'));
const write = (root, name, text) => {
  fs.mkdirSync(path.dirname(path.join(root, name)), { recursive: true });
  fs.writeFileSync(path.join(root, name), text);
};

(async () => {
  const dataDir = tmp(),
    folder = tmp(),
    server = tmp();
  const state = {
    version: 6,
    settings: { theme: 'ink' },
    projects: [{ id: 'p1', name: 'Café Ação', path: 'C:/x' }],
    chats: [
      {
        id: 'c1',
        title: 'Plano do café',
        provider: 'claude',
        projectId: 'p1',
        createdAt: T0,
        updatedAt: T0,
        messages: [{ id: 'm1', role: 'user', text: 'Como fica o cardápio?', createdAt: T0 }],
      },
    ],
    backup: { folder: 'Z:/antiga', auto: 'weekly', keep: 5 },
  };
  write(dataDir, 'attachments/c1/menu.txt', 'três itens');
  write(dataDir, 'skills/revisar/SKILL.md', 'Revise.');
  write(server, 'wiki/ws1/decisions/porta.md', 'Usar 8080.');
  write(server, 'db/indice.txt', 'índice');
  const memory = {
    profile: async () => [],
    backupTo: async (file) => execFileSync('tar', ['-czf', path.basename(file), '-C', server, 'wiki', 'db'], {
      cwd: path.dirname(file),
    }),
  };
  for (const [name, password] of [
    ['electron.zip', ''],
    ['electron.vesta', 'senha-de-teste-123'],
  ]) {
    const made = await B.createBackup({ state, dataDir, memory, folder, password, now: new Date(T0) });
    if (made.memoryError) throw new Error(made.memoryError);
    fs.copyFileSync(made.file, path.join(__dirname, name));
  }
  for (const dir of [dataDir, folder, server]) fs.rmSync(dir, { recursive: true, force: true });
})();
