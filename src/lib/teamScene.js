// The free scene of a team (visual v3), renderer side (pure): which scene a team shows, the bridge that reads what the
// scene sends (only from its own frame, checked, rate-limited) and the shape of a wire over the scene.
// The rules live in electron/shared/team-scene.cjs, shared with the main process.
import shared from '../../electron/shared/team-scene.cjs';

export const {
  HUMAN,
  STAGE_W,
  STAGE_H,
  STATES,
  TALK_MS,
  READY_TIMEOUT_MS,
  PRESETS,
  presetOf,
  normalizeSceneVisual,
  sceneUrl,
  readSceneMessage,
  rateGate,
  sceneState,
  sceneMembers,
  sceneKind,
} = shared;

// The scene shown right now: { url, key } of the saved v3 visual when it is on, else null (classic or v1 art).
export function activeScene(team) {
  const v = normalizeSceneVisual(team?.visual);
  if (!v || !v.enabled) return null;
  const url = sceneUrl(team.id, v);
  return url ? { url, key: url + '#' + v.createdAt, name: v.name, preset: v.preset || null } : null;
}

// What the desk does with a message from the frame. `source` is the frame's window: anything from elsewhere, of the
// wrong shape or too frequent is ignored (returns null). Never evaluates or injects anything the scene sends.
export function createSceneBridge({ ids, frameWindow, gate = rateGate() }) {
  let ready = false;
  return (event) => {
    if (!event || event.source == null || event.source !== frameWindow()) return null;
    const msg = readSceneMessage(event.data, ids);
    if (!msg) return null;
    if (msg.type === 'ready') {
      ready = true;
      return msg;
    }
    // "anchors" only after "ready", and at most a few per second.
    return ready && gate() ? msg : null;
  };
}

// A wire between two anchors of the scene (pixels of the desk): a soft arch, bent up so it clears the characters.
export function sceneCurve([x1, y1], [x2, y2], k = 1) {
  const dx = x2 - x1,
    dy = y2 - y1,
    len = Math.hypot(dx, dy) || 1;
  const nx = -dy / len,
    ny = dx / len,
    bend = Math.min(140 * k, len * 0.22),
    lift = 40 * k;
  const c1 = [x1 + dx * 0.3 + nx * bend, y1 + dy * 0.3 + ny * bend - lift];
  const c2 = [x1 + dx * 0.7 + nx * bend, y1 + dy * 0.7 + ny * bend - lift];
  const r = (n) => Math.round(n * 10) / 10;
  return `M${r(x1)},${r(y1)} C${r(c1[0])},${r(c1[1])} ${r(c2[0])},${r(c2[1])} ${r(x2)},${r(y2)}`;
}

// What each member (and the person) is doing for the scene: the desk's state, "talking" while a packet is fresh.
export function sceneStates(team, { memberState, asks = 0, talking = {} }) {
  const out = {};
  for (const m of team.members) out[m.id] = sceneState(memberState(team, m), !!talking[m.id]);
  out[HUMAN] = sceneState(asks ? 'waiting' : 'idle', !!talking[HUMAN]);
  return out;
}
// Only what changed since the last time (the scene gets one `state` per change).
export const changedStates = (prev, next) => Object.entries(next).filter(([id, s]) => prev[id] !== s);
