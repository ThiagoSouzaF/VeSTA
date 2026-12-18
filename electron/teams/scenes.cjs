// The scenes of the teams (visual v3): where they are kept and the vesta-scene:// scheme that serves them to the desk.
//   vesta-scene://preset/<id>          a ready-made scene shipped with the app (electron/teams/scenes/<id>.html)
//   vesta-scene://team/<teamId>?v=<n>  a team's own (generated) scene: <userData>/team-scenes/<teamId>.html
//   vesta-scene://draft/<token>        a scene being generated (teams/scene-gen.cjs), kept in memory only while the
//                                      generation exists, under a random token
// A scene runs in a sandboxed frame with an opaque origin and no network: the response carries its own CSP (with
// `sandbox allow-scripts`, so it stays opaque even outside the frame) and is read again on each load (no-store).
// The document is checked (shared/team-scene.cjs) when it is written and again when it is served.
const fs = require('node:fs'),
  path = require('node:path');
const { randomBytes } = require('node:crypto');
const { writeAtomic } = require('../util/sys.cjs');
const S = require('../shared/team-scene.cjs');

const SCHEME = 'vesta-scene';
const privileges = { scheme: SCHEME, privileges: { standard: true, secure: true } };
const CSP =
  "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; " +
  "media-src data: blob:; base-uri 'none'; form-action 'none'; sandbox allow-scripts";
const PRESETS_DIR = path.join(__dirname, 'scenes');
const TEAM_ID = /^[\w-]{1,60}$/;
const TOKEN = /^[a-f0-9]{32}$/;

// Drafts of the generation: token -> html, in memory. put() checks the document like a saved scene.
function createDrafts() {
  const map = new Map();
  return {
    put(html) {
      const check = S.validateScene(html);
      if (!check.ok) throw new Error(check.errors.join('; '));
      const token = randomBytes(16).toString('hex');
      map.set(token, html);
      return token;
    },
    get: (token) => (TOKEN.test(String(token)) ? (map.get(token) ?? null) : null),
    drop: (token) => map.delete(token),
    get size() {
      return map.size;
    },
  };
}

// root: <userData>/team-scenes. presetsDir: tests.
function createSceneStore({ root, presetsDir = PRESETS_DIR }) {
  const fileOf = (teamId) => {
    if (!TEAM_ID.test(String(teamId))) throw new Error('id de equipe inválido');
    return path.join(root, teamId + '.html');
  };
  const read = (file) => {
    try {
      return fs.readFileSync(file, 'utf8');
    } catch {
      return null;
    }
  };
  const drafts = createDrafts();
  return {
    root,
    drafts,
    preset: (id) => (S.presetOf(id) ? read(path.join(presetsDir, id + '.html')) : null),
    read: (teamId) => (TEAM_ID.test(String(teamId)) ? read(fileOf(teamId)) : null),
    // Checked here too: what is written is always servable.
    write(teamId, html) {
      const check = S.validateScene(html);
      if (!check.ok) throw new Error(check.errors.join('; '));
      writeAtomic(fileOf(teamId), html);
    },
    remove(teamId) {
      if (TEAM_ID.test(String(teamId))) fs.rmSync(fileOf(teamId), { force: true });
    },
    // At start: files of teams that are gone (a restore, a crash between saving and removing).
    prune(teamIds) {
      const keep = new Set(teamIds.map((id) => id + '.html'));
      let names = [];
      try {
        names = fs.readdirSync(root);
      } catch {}
      for (const n of names) if (!keep.has(n)) fs.rmSync(path.join(root, n), { force: true, recursive: true });
    },
  };
}

// The document of a vesta-scene:// address, or null (unknown, missing or no longer valid).
function sceneFor(url, store) {
  let u;
  try {
    u = new URL(url);
  } catch {
    return null;
  }
  const id = decodeURIComponent(u.pathname.slice(1));
  const html =
    u.hostname === 'preset'
      ? store.preset(id)
      : u.hostname === 'team'
        ? store.read(id)
        : u.hostname === 'draft'
          ? (store.drafts?.get(id) ?? null)
          : null;
  return html !== null && S.validateScene(html).ok ? html : null;
}

const headers = {
  'content-type': 'text/html; charset=utf-8',
  'content-security-policy': CSP,
  'x-content-type-options': 'nosniff',
  'referrer-policy': 'no-referrer',
  'cache-control': 'no-store',
};
// After app ready. `getStore()` -> the scene store (created with the services).
function handleScheme(protocol, getStore) {
  protocol.handle(SCHEME, (request) => {
    const store = getStore();
    const html = request.method === 'GET' && store ? sceneFor(request.url, store) : null;
    if (html === null) return new Response('', { status: 404, headers: { 'x-content-type-options': 'nosniff' } });
    return new Response(html, { headers });
  });
}

module.exports = { SCHEME, CSP, privileges, createSceneStore, createDrafts, sceneFor, handleScheme, headers };
