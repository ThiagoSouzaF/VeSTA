// The free scene of a team (visual v3, pure, shared with the renderer): a self-contained HTML document that draws and
// animates the whole desk in a sandboxed frame (no network, opaque origin); VeSTA only talks to it by postMessage and
// draws the tags, wires and packets on top (the messages of the contract: README, "Visual das equipes").
// Here: the saved shape of the visual, the check of a scene document, the check of what the scene sends back
// (ready / anchors) and the states VeSTA sends.
const HUMAN = 'voce';
const VERSION = 3;
const KIND = 'scene';
// The logical space of the scene: everything it sends is in these coordinates.
const STAGE_W = 1600;
const STAGE_H = 900;
const MAX_BYTES = 1.5 * 1024 * 1024;
const STATES = ['idle', 'working', 'talking', 'waiting'];
// How long a sender/receiver shows "talking" after a packet leaves or reaches it.
const TALK_MS = 2400;
// Without "ready" in this time the desk goes back to the classic look.
const READY_TIMEOUT_MS = 5000;
// "anchors" again (characters that move): at most this many per second; more are dropped.
const ANCHORS_PER_SEC = 12;

// The ready-made scenes shipped with the app (electron/teams/scenes/<id>.html).
const PRESETS = [
  { id: 'manga', name: 'Mangá', description: 'Redação em nanquim e retícula, traço de mangá e balões.' },
  { id: 'pixel', name: 'Pixel art', description: 'Escritório 16 bits com sprites animados quadro a quadro.' },
  { id: 'aquarela', name: 'Aquarela', description: 'Ateliê em aquarela, papel com textura e luz da tarde.' },
  { id: 'cyberpunk', name: 'Cyberpunk', description: 'Sala de comando com neon, chuva e hologramas.' },
];
const presetOf = (id) => PRESETS.find((p) => p.id === id) || null;
const ID = /^[\w-]{1,60}$/;

const bytes = (s) => (typeof TextEncoder === 'function' ? new TextEncoder().encode(s).length : s.length);

// What a scene document may not have (defence on top of the CSP, which already blocks the network): a clear reason.
const NETWORK = /^\s*(?:https?:)?\/\//i;
function sceneProblems(html) {
  if (typeof html !== 'string' || !html.trim()) return ['a cena está vazia'];
  const out = [];
  if (bytes(html) > MAX_BYTES) out.push('a cena passa de 1,5 MB');
  // A tag has no space after "<" and goes on with an attribute or ends (`y < base`, `a<base ? 1 : 2` are JS).
  if (/<base(?:\s+[a-z][\w-]*\s*(?:=|\/?>|\s)|\s*\/?>)/i.test(html)) out.push('a cena não pode ter <base>');
  if (/<meta\s[^>]*http-equiv\s*=\s*["']?\s*refresh/i.test(html)) out.push('a cena não pode ter meta refresh');
  // Any address that leaves the file: http(s):// or protocol-relative //.
  const urls = [
    ...html.matchAll(/\b(?:src|href|action|poster|xlink:href)\s*=\s*["']?([^"'\s>]*)/gi),
    ...html.matchAll(/url\(\s*["']?([^"')]*)/gi),
    ...html.matchAll(/@import\s+(?:url\(\s*)?["']?([^"');\s]*)/gi),
    ...html.matchAll(/\bimport\s*(?:\(\s*)?["']([^"']*)["']/g),
    ...html.matchAll(/\bfrom\s+["']([^"']*)["']/g),
  ];
  const remote = urls.map((m) => m[1]).filter((u) => NETWORK.test(u));
  if (remote.length)
    out.push(
      'a cena não pode carregar nada da rede (' + remote.slice(0, 2).join(', ') + '): desenhe tudo no próprio arquivo'
    );
  return out;
}
const validateScene = (html) => {
  const errors = sceneProblems(html);
  return { ok: !errors.length, errors };
};

// The saved v3 visual, cleaned (null when it is not one). A generated scene (no preset) lives in a file of the data
// folder; `rev` changes with each new file so the frame never shows a cached one.
function normalizeSceneVisual(v) {
  if (!v || v.version !== VERSION || v.kind !== KIND) return null;
  const preset = v.preset == null ? null : presetOf(v.preset)?.id;
  if (v.preset != null && !preset) return null;
  const clip = (s, n) => String(s ?? '').slice(0, n);
  return {
    version: VERSION,
    kind: KIND,
    ...(preset ? { preset } : {}),
    name: clip(v.name, 40).trim() || presetOf(preset)?.name || 'Cena',
    ...(v.prompt ? { prompt: clip(v.prompt, 500) } : {}),
    ...(v.provider ? { provider: clip(v.provider, 20) } : {}),
    ...(v.model ? { model: clip(v.model, 80) } : {}),
    createdAt: Number(v.createdAt) || 0,
    ...(preset ? {} : { rev: Math.max(1, Math.floor(Number(v.rev) || 1)) }),
    enabled: v.enabled !== false,
  };
}
const isScene = (v) => !!normalizeSceneVisual(v);
// A scene of the team's own (a file in the data folder), not a ready-made one.
const ownScene = (v) => !!normalizeSceneVisual(v) && !v.preset;
// The address of a team's scene: the preset's, or the team's own file (scheme served by electron/teams/scenes.cjs).
function sceneUrl(teamId, v) {
  const s = normalizeSceneVisual(v);
  if (!s || !ID.test(String(teamId))) return null;
  return s.preset
    ? 'vesta-scene://preset/' + s.preset
    : 'vesta-scene://team/' + encodeURIComponent(teamId) + '?v=' + s.rev;
}

// A draft of the generation (teams/scene-gen.cjs), served from memory while it exists.
const DRAFT = /^[a-f0-9]{32}$/;
const draftUrl = (token) => (DRAFT.test(String(token)) ? 'vesta-scene://draft/' + token : null);

// ---- what the scene says ---------------------------------------------------------------------------------------
const inRange = (n, max) => typeof n === 'number' && Number.isFinite(n) && n >= 0 && n <= max;
const plain = (o) => !!o && typeof o === 'object' && !Array.isArray(o);
// Too many keys is not a team: refuse before reading.
const MAX_KEYS = 32;
function points(o, ids, read) {
  if (!plain(o) || Object.keys(o).length > MAX_KEYS) return null;
  const out = {};
  for (const id of ids) {
    const p = Object.hasOwn(o, id) ? read(o[id]) : null;
    if (!p) return null;
    out[id] = p;
  }
  return out;
}
const seatOf = (p) => (plain(p) && inRange(p.x, STAGE_W) && inRange(p.y, STAGE_H) ? { x: p.x, y: p.y } : null);
const anchorOf = (p) =>
  Array.isArray(p) && p.length === 2 && inRange(p[0], STAGE_W) && inRange(p[1], STAGE_H) ? [p[0], p[1]] : null;

// A message from the scene, checked against the ids of the team (members + voce). Returns a clean copy or null:
//   { type: 'ready', seats: { id: {x, y} }, anchors: { id: [x, y] } } | { type: 'anchors', anchors }
function readSceneMessage(data, ids) {
  if (!plain(data) || typeof data.type !== 'string') return null;
  if (data.type === 'ready') {
    const seats = points(data.seats, ids, seatOf);
    const anchors = points(data.anchors, ids, anchorOf);
    return seats && anchors ? { type: 'ready', seats, anchors } : null;
  }
  if (data.type === 'anchors') {
    const anchors = points(data.anchors, ids, anchorOf);
    return anchors ? { type: 'anchors', anchors } : null;
  }
  return null;
}
// A gate for "anchors": true while under ANCHORS_PER_SEC in the last second.
function rateGate(perSec = ANCHORS_PER_SEC, now = () => Date.now()) {
  let stamps = [];
  return () => {
    const t = now();
    stamps = stamps.filter((s) => t - s < 1000);
    if (stamps.length >= perSec) return false;
    stamps.push(t);
    return true;
  };
}

// ---- what VeSTA says -------------------------------------------------------------------------------------------
// The desk's state of a member (shared/teams.cjs memberState: idle, working, waiting, stopped) -> the scene's state.
// A packet leaving or arriving makes it "talking" for a moment.
const SCENE_OF = { working: 'working', waiting: 'waiting', idle: 'idle', stopped: 'idle' };
const sceneState = (state, talking = false) => (talking ? 'talking' : SCENE_OF[state] || 'idle');
// The cast of the init message: the team's members and the person.
const sceneMembers = (team) => [
  ...team.members.map((m) => ({ id: m.id, name: m.name, role: m.role, lead: !!m.lead })),
  { id: HUMAN, name: 'Você', role: 'aprova e decide', lead: false },
];
const KINDS = ['task', 'ask', 'answer', 'review', 'human'];
const sceneKind = (k) => (KINDS.includes(k) ? k : 'answer');

module.exports = {
  HUMAN,
  VERSION,
  KIND,
  STAGE_W,
  STAGE_H,
  MAX_BYTES,
  STATES,
  TALK_MS,
  READY_TIMEOUT_MS,
  ANCHORS_PER_SEC,
  PRESETS,
  presetOf,
  validateScene,
  normalizeSceneVisual,
  isScene,
  ownScene,
  sceneUrl,
  draftUrl,
  readSceneMessage,
  rateGate,
  sceneState,
  sceneMembers,
  sceneKind,
};
