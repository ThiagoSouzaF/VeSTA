// Permission requests from agents (and their subagents) waiting for the user's answer, plus the per-chat
// "always allow" rules. Provider drivers call ask(); the UI answers through answer().
const { randomUUID } = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const clip = (v, n) => String(v == null ? '' : v).slice(0, n);
// Codex wraps commands as `"...powershell.exe" -Command '<cmd>'`: show and match the inner command.
function plainCommand(command) {
  const s = String(command || '').trim();
  const m = /powershell(?:\.exe)?"?\s+(?:-NoProfile\s+)?-Command\s+(['"])([\s\S]*)\1\s*$/i.exec(s);
  return (m ? m[2] : s).trim();
}
// "Always in this chat" covers the same program for commands (`npm …`), or the whole tool otherwise.
function ruleFor({ tool, command }) {
  if (command) {
    const word = plainCommand(command)
      .split(/\s+/)[0]
      .replace(/^["']|["']$/g, '')
      .split(/[\\/]/)
      .pop()
      .toLowerCase();
    if (word) return { key: 'cmd:' + word, label: 'comandos "' + word + ' …"' };
  }
  const name = String(tool || 'ferramenta').toLowerCase();
  return {
    key: 'tool:' + name,
    label: name === 'edit' || name === 'write' ? 'edições de arquivo' : 'a ferramenta ' + tool,
  };
}
// A confined hidden chat (chat.confine, the scene generation) answers its own permission requests and nobody is asked:
// only a write to EXACTLY <dir>/scene.html goes through. Anything else is denied: any other file (a .claude/settings.json,
// an .opencode plugin or opencode.json would run on the CLI's next start in that folder), commands, the web, MCP. A path
// is accepted only when its folder is <dir> itself (compared after realpath, so 8.3 names and junctions of the folder do
// not matter, case-insensitive on Windows) and its own name is literally scene.html: no "..", no UNC or device path
// (\\server, \\?\), no alternate data stream (scene.html:x), no trailing dot or space, no 8.3 alias of the file, and an
// existing scene.html must be a plain file (not a link, junction or hard link). teams/scene-gen.cjs also wipes every
// other entry of the folder before each turn and each render.
// `request.detail`: the path(s) of the edit (Claude: file_path; Codex: the changed paths joined by ", "; OpenCode: the
// file path). Codex and OpenCode's apply_patch also send `request.changes` ([{ path, kind, movePath }]): only an add or
// update of scene.html that does not move the file passes.
const EDIT_TOOLS = /^(edit|write|multiedit|apply_patch|patch)$/i;
const SCENE_FILE = 'scene.html';
const CONFINED =
  'Nesta tarefa só dá para editar o arquivo scene.html da pasta de trabalho; outros arquivos, comandos, rede e outras pastas estão bloqueados.';
const win = process.platform === 'win32';
const same = (a, b) => (win ? a.toLowerCase() === b.toLowerCase() : a === b);
const realDir = (d) => {
  try {
    return fs.realpathSync.native(d);
  } catch {
    return null;
  }
};
function isSceneFile(dir, p) {
  const raw = String(p || '');
  if (!raw || raw !== raw.trim() || raw.includes('\0')) return false;
  if (/^[\\/]{2}/.test(raw)) return false; // UNC and \\?\ / \\.\ device paths
  if (/^[a-z]:(?![\\/])/i.test(raw)) return false; // drive-relative (C:scene.html): depends on that drive's cwd
  if (raw.split(/[\\/]/).some((seg) => seg === '..')) return false;
  // A colon only right after a drive letter: anything else is an alternate data stream (scene.html:x, ::$DATA).
  if (raw.replace(/^[a-z]:/i, '').includes(':')) return false;
  const base = realDir(dir);
  if (!base) return false;
  const full = path.resolve(dir, raw);
  if (path.basename(full) !== SCENE_FILE && !(win && path.basename(full).toLowerCase() === SCENE_FILE)) return false;
  const parent = realDir(path.dirname(full));
  if (!parent || !same(parent, base)) return false;
  let st = null;
  try {
    st = fs.lstatSync(full);
  } catch {
    return true; // not there yet: created by this edit, right in the folder
  }
  if (!st.isFile() || st.isSymbolicLink() || st.nlink > 1) return false;
  // Also catches a name that only became scene.html through an alias: the real file must be <base>/scene.html.
  const real = realDir(full);
  return !!real && same(real, path.join(base, SCENE_FILE));
}
function confinedAnswer(dir, request = {}) {
  const deny = { allow: false, message: CONFINED };
  if (!dir || !EDIT_TOOLS.test(String(request.tool || '')) || request.grantRoot) return deny;
  if (Array.isArray(request.changes)) {
    const ok =
      request.changes.length > 0 &&
      request.changes.every(
        (c) => c && (c.kind === 'add' || c.kind === 'update') && !c.movePath && isSceneFile(dir, c.path)
      );
    return ok ? { allow: true } : deny;
  }
  const paths = String(request.detail || '')
    .split(/,\s+/)
    .filter(Boolean);
  return paths.length && paths.every((p) => isSceneFile(dir, p)) ? { allow: true } : deny;
}
class Permissions {
  // onUpdate(chatId, record) persists and broadcasts; rules(chatId) returns that chat's saved rule list (mutable).
  constructor({ onUpdate, rules }) {
    this.onUpdate = onUpdate;
    this.rules = rules;
    this.pending = new Map();
  }
  ask(chatId, request) {
    const rule = ruleFor(request);
    const record = {
      id: randomUUID(),
      chatId,
      provider: request.provider,
      tool: clip(request.tool, 80),
      title: clip(request.title, 200),
      command: request.command ? clip(plainCommand(request.command), 4000) : '',
      detail: clip(request.detail, 4000),
      subagent: request.subagent ? clip(request.subagent, 200) : '',
      rule: rule.label,
      createdAt: Date.now(),
      status: 'pending',
    };
    const saved = this.rules(chatId);
    if (saved?.includes(rule.key)) {
      record.status = 'auto';
      record.answeredAt = Date.now();
      this.onUpdate(chatId, record);
      return Promise.resolve({ allow: true, always: true });
    }
    this.onUpdate(chatId, record);
    return new Promise((resolve) => this.pending.set(record.id, { record, rule, resolve }));
  }
  // decision: 'once' | 'always' | 'deny'
  answer(id, decision) {
    const p = this.pending.get(id);
    if (!p) return false;
    this.pending.delete(id);
    const allow = decision === 'once' || decision === 'always';
    if (decision === 'always') {
      const saved = this.rules(p.record.chatId);
      if (saved && !saved.includes(p.rule.key)) saved.push(p.rule.key);
    }
    Object.assign(p.record, {
      status: allow ? (decision === 'always' ? 'always' : 'allowed') : 'denied',
      answeredAt: Date.now(),
    });
    this.onUpdate(p.record.chatId, p.record);
    p.resolve({
      allow,
      always: decision === 'always',
      message: allow ? undefined : 'O usuário negou esta ação no VeSTA.',
    });
    return true;
  }
  // A stopped or finished response leaves nothing waiting: pending requests are denied.
  cancelChat(chatId, reason = 'cancelled') {
    for (const [id, p] of this.pending)
      if (p.record.chatId === chatId) {
        this.pending.delete(id);
        Object.assign(p.record, { status: reason, answeredAt: Date.now() });
        this.onUpdate(chatId, p.record);
        p.resolve({ allow: false, message: 'A resposta foi interrompida.' });
      }
  }
  waiting(chatId) {
    return [...this.pending.values()].filter((p) => p.record.chatId === chatId).map((p) => p.record);
  }
}
module.exports = { Permissions, ruleFor, plainCommand, confinedAnswer };
