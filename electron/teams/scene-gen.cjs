// The generation of a team's scene (visual v3) by an AI, in rounds: the AI writes scene.html, VeSTA renders it offscreen
// (teams/scene-render.cjs), and the AI gets the captures and the measures back to criticize and fix, like the agents
// that made the ready-made styles.
//   - A temporary folder (os.tmpdir()/vesta-scene-gen-*, removed at the end) with the AI's work folder cena/, that holds
//     ONLY scene.html (a ready-made style or a minimal skeleton), and revisao/ (the captures) beside it. The guide
//     (electron/teams/scene-guide) and the cast go inside the first turn's text, not as files.
//   - One hidden conversation of several turns (refine/ask.cjs session: out of Conversas, of the phone and of the
//     memory) confined to cena/: it can write only cena/scene.html; commands and the web are denied
//     (ai/permissions.cjs confinedAnswer). Before each turn and each render everything else in cena/ is deleted
//     (keepOnlyScene): a file the AI managed to leave there (.claude/settings.json, .opencode/, opencode.json...) would
//     be configuration, even code, that the CLI loads when it starts again in that folder for the next turn.
//   - Each round: the AI's turn, then the check (validateScene + the render). The result is the LAST round that passes
//     (ready, no errors, every seat and anchor); none passes -> an error and the saved look stays.
//   - The candidate is served as vesta-scene://draft/<token> (memory only) for the preview until it is applied or
//     discarded. Progress goes out as `team-scene-gen` events (and status()).
// deps (tests): { asker, render({ html, cast, outDir, isCancelled }), visual, emit, turnMs, guideDir, presetsDir, tmp }
const fs = require('node:fs'),
  path = require('node:path'),
  os = require('node:os');
const { randomUUID } = require('node:crypto');
const { UserError } = require('../app/errors.cjs');
const S = require('../shared/team-scene.cjs');
const R = require('./scene-review.cjs');
const SCENE_TURN_MS = 25 * 60 * 1000;

const GUIDE_DIR = path.join(__dirname, 'scene-guide');
const PRESETS_DIR = path.join(__dirname, 'scenes');
const PREFIX = 'vesta-scene-gen-';
const MAX_ROUNDS = 5;
const DEFAULT_ROUNDS = 3;
// The AIs that receive the captures as images (attachments/rules.cjs); Drael cannot be confined to a folder.
const VISION = new Set(['claude', 'codex', 'opencode']);
const PROVIDERS = new Set(['claude', 'codex', 'opencode']);
const PHASES = {
  drawing: 'IA desenhando',
  insisting: 'IA refazendo (a rodada não tinha mudado nada)',
  checking: 'VeSTA conferindo',
};
const short = (t, n = 280) => {
  const s = String(t || '')
    .replace(/\s+/g, ' ')
    .trim();
  return s.length > n ? s.slice(0, n - 1) + '…' : s;
};

const SCENE_FILE = 'scene.html';
// Deletes from the work folder everything that is not a plain scene.html (a link, a junction, a hard link or a folder
// named scene.html go too). Returns the names removed.
function keepOnlyScene(dir) {
  const removed = [];
  for (const name of fs.readdirSync(dir)) {
    const full = path.join(dir, name);
    let st = null;
    try {
      st = fs.lstatSync(full);
    } catch {}
    if (name === SCENE_FILE && st && st.isFile() && !st.isSymbolicLink() && st.nlink <= 1) continue;
    fs.rmSync(full, { recursive: true, force: true, maxRetries: 3 });
    removed.push(name);
  }
  return removed;
}
// scene.html's text, only when it is a plain file of the folder ('' otherwise).
function readScene(dir) {
  const full = path.join(dir, SCENE_FILE);
  try {
    const st = fs.lstatSync(full);
    if (!st.isFile() || st.isSymbolicLink() || st.nlink > 1) return '';
    return fs.readFileSync(full, 'utf8');
  } catch {
    return '';
  }
}
const clampRounds = (n) => Math.min(MAX_ROUNDS, Math.max(1, Math.floor(Number(n) || DEFAULT_ROUNDS)));
// The style's name from the document's <title> (the guide asks for one).
function titleOf(html) {
  const m = /<title[^>]*>([^<]{1,120})<\/title>/i.exec(html || '');
  return m ? m[1].replace(/\s+/g, ' ').trim().slice(0, 40) : '';
}
function readGuide(dir) {
  return fs
    .readdirSync(dir)
    .filter((f) => f.endsWith('.md'))
    .sort()
    .map((f) => ({ name: f, text: fs.readFileSync(path.join(dir, f), 'utf8') }));
}

function createSceneGenerator(ctx, deps = {}) {
  const store = ctx.store;
  const asker = () => deps.asker || ctx.refineAsker;
  const visual = () => deps.visual || require('./visual.cjs').createTeamVisual(ctx);
  const emit = deps.emit || ((e) => ctx.emit?.(e));
  const guideDir = deps.guideDir || GUIDE_DIR;
  const presetsDir = deps.presetsDir || PRESETS_DIR;
  const tmp = deps.tmp || os.tmpdir();
  // Writing a whole scene from nothing takes a strong model close to 10 minutes in one go: a turn gets more room here.
  const turnMs = deps.turnMs || SCENE_TURN_MS;
  let renderer = null;
  const render = deps.render || ((o) => (renderer ||= require('./scene-render.cjs').createSceneRenderer()).render(o));
  const drafts = () => ctx.teamScenes?.drafts;
  const gens = new Map(); // team id -> generation

  const find = (id) => {
    const t = (store.state.teams ||= []).find((x) => x.id === id);
    if (!t) throw new UserError('Equipe não encontrada');
    return t;
  };
  // What the screen sees of a generation.
  const view = (g) =>
    g && {
      genId: g.genId,
      status: g.status,
      round: g.round,
      rounds: g.rounds,
      phase: g.phase,
      phaseLabel: PHASES[g.phase] || '',
      thumb: g.thumb || null,
      measures: g.measures || [],
      history: g.history || [],
      passed: g.passed,
      prompt: g.prompt,
      base: g.base,
      provider: g.provider,
      model: g.model,
      vision: g.vision,
      candidate: g.candidate ? { url: g.candidate.url, name: g.candidate.name, round: g.candidate.round } : null,
      error: g.error || '',
      note: g.note || '',
    };
  const tell = (g) => emit({ type: 'team-scene-gen', teamId: g.teamId, gen: view(g) });
  const forget = (g) => {
    if (g?.candidate) drafts()?.drop(g.candidate.token);
    if (g) gens.delete(g.teamId);
  };

  // Starts a generation for the team (one at a time per team); returns its view at once, the rounds go on.
  function start({ id, prompt, base = null, provider, model = '', rounds }) {
    const t = find(id);
    const request = String(prompt || '').trim();
    if (!request) throw new UserError('Escreva o pedido da cena (por exemplo: "uma redação de jornal dos anos 40")');
    if (!PROVIDERS.has(provider))
      throw new UserError(
        provider === 'drael'
          ? 'O Drael não tem como limitar a edição a uma pasta. Escolha Claude, Codex ou OpenCode.'
          : 'Escolha a IA que vai desenhar'
      );
    if (base != null && !S.presetOf(base)) throw new UserError('Esse estilo base não existe');
    if (gens.get(id)?.status === 'running') throw new UserError('Já tem uma cena sendo gerada para esta equipe');
    forget(gens.get(id));
    const g = {
      genId: randomUUID(),
      teamId: id,
      status: 'running',
      round: 0,
      rounds: clampRounds(rounds),
      phase: 'drawing',
      passed: [],
      history: [],
      prompt: request.slice(0, 500),
      base: base || null,
      provider,
      model: String(model || ''),
      vision: VISION.has(provider),
      cancelled: false,
      session: null,
    };
    gens.set(id, g);
    // The session is opened here so an AI that is not installed fails the call itself.
    g.root = fs.mkdtempSync(path.join(tmp, PREFIX));
    g.dir = path.join(g.root, 'cena');
    try {
      fs.mkdirSync(g.dir);
      g.session = asker().session({
        provider,
        model: g.model,
        title: 'Cena da equipe',
        mode: 'edit',
        workdir: g.dir,
        confine: true,
      });
    } catch (e) {
      fs.rmSync(g.root, { recursive: true, force: true });
      gens.delete(id);
      throw e;
    }
    run(g, t).catch(() => {});
    return view(g);
  }

  async function run(g, team) {
    const cast = S.sceneMembers(team);
    const sceneFile = path.join(g.dir, SCENE_FILE);
    let best = null;
    try {
      const baseHtml = fs.readFileSync(
        g.base ? path.join(presetsDir, g.base + '.html') : path.join(guideDir, 'esqueleto.html'),
        'utf8'
      );
      fs.writeFileSync(sceneFile, baseHtml);
      let prev = baseHtml,
        fixes = [];
      const guide = readGuide(guideDir);
      fs.mkdirSync(path.join(g.root, 'revisao'));
      let text = R.firstText({
        request: g.prompt,
        cast,
        base: g.base ? S.presetOf(g.base).name : null,
        rounds: g.rounds,
        guide: guide.map((f) => f.text).join('\n\n'),
      });
      let files = [];
      for (let k = 1; k <= g.rounds; k++) {
        Object.assign(g, { round: k, phase: 'drawing' });
        tell(g);
        keepOnlyScene(g.dir);
        // Each round leaves a line: the AI's answer (short) or its error, whether scene.html changed, the time.
        const entry = { round: k, changed: false, insisted: false, reply: '', error: '', seconds: 0 };
        const t0 = Date.now();
        g.history.push(entry);
        let stopped = false;
        try {
          entry.reply = short(await g.session.turn(text, { files, timeoutMs: turnMs }));
        } catch (e) {
          entry.error = short(e.message || String(e));
          entry.seconds = Math.round((Date.now() - t0) / 1000);
          if (g.cancelled) throw e;
          // The turn ran out but scene.html may already be written (the AI was about to close its turn): check it.
          keepOnlyScene(g.dir);
          const written = readScene(g.dir);
          stopped = true;
          if (!written || written === prev) {
            if (!best) throw e;
            g.note = 'A rodada ' + k + ' não terminou (' + e.message + '); ficou a rodada ' + best.round + '.';
            break;
          }
        }
        if (g.cancelled) throw new UserError('Cancelado.');
        keepOnlyScene(g.dir);
        let html = readScene(g.dir);
        // A review round that answered without touching scene.html is asked once more, directly (the real AI tends to
        // "not risk" a scene that passed, and the round is lost).
        if (k > 1 && html === prev && !stopped) {
          entry.insisted = true;
          g.phase = 'insisting';
          tell(g);
          try {
            entry.reply = short(await g.session.turn(R.insistText(fixes), { timeoutMs: turnMs }));
          } catch (e) {
            if (g.cancelled) throw e;
            entry.error = short(e.message || String(e));
          }
          if (g.cancelled) throw new UserError('Cancelado.');
          keepOnlyScene(g.dir);
          html = readScene(g.dir);
        }
        entry.changed = html !== prev;
        entry.seconds = Math.round((Date.now() - t0) / 1000);
        prev = html;
        g.phase = 'checking';
        tell(g);
        const check = S.validateScene(html);
        const outDir = path.join(g.root, 'revisao', 'rodada-' + k);
        const result = check.ok
          ? await render({ html, cast, outDir, isCancelled: () => g.cancelled })
          : { ready: false, errors: [], problems: check.errors.map((e) => 'documento recusado: ' + e), shots: [] };
        result.valid = check.ok;
        if (g.cancelled) throw new UserError('Cancelado.');
        if (R.passes(result)) {
          best = { html, round: k };
          g.passed.push(k);
        }
        g.measures = R.measureLines(result);
        if (result.thumb) g.thumb = result.thumb;
        tell(g);
        fixes = R.fixList(result);
        if (k < g.rounds) {
          text = R.reviewText({
            round: k,
            rounds: g.rounds,
            result,
            vision: g.vision,
            shots: result.shots || [],
            changed: entry.changed,
          });
          files = g.vision ? (result.shots || []).map((s) => s.file) : [];
        }
      }
      if (!best)
        throw new UserError(
          'Nenhuma rodada passou na conferência (' +
            (g.measures || [])
              .filter((l) => /^(PROBLEMA|ERRO|SEM)/.test(l))
              .slice(0, 2)
              .join('; ') +
            '). O visual de antes foi mantido.'
        );
      const token = drafts().put(best.html);
      g.candidate = {
        token,
        url: S.draftUrl(token),
        html: best.html,
        round: best.round,
        name: titleOf(best.html) || (g.base ? S.presetOf(g.base).name : 'Cena gerada'),
      };
      Object.assign(g, { status: 'done', phase: null });
    } catch (e) {
      Object.assign(g, {
        status: g.cancelled ? 'cancelled' : 'error',
        phase: null,
        error: g.cancelled ? '' : e.message || String(e),
      });
    } finally {
      g.session.close();
      g.session = null;
      fs.rmSync(g.root, { recursive: true, force: true, maxRetries: 3 });
      if (gens.get(g.teamId) === g) tell(g);
    }
  }

  const status = ({ id }) => view(gens.get(id)) || null;
  function cancel({ id }) {
    const g = gens.get(id);
    if (!g || g.status !== 'running') return false;
    g.cancelled = true;
    g.session?.cancel();
    return true;
  }
  // Leaves a finished generation (its draft goes); a running one is cancelled first.
  function discard({ id }) {
    const g = gens.get(id);
    if (!g) return false;
    if (g.status === 'running') cancel({ id });
    forget(g);
    return true;
  }
  // Saves the candidate as the team's scene (checked again by applyScene).
  function apply({ id, genId }) {
    const g = gens.get(id);
    if (!g?.candidate || (genId && g.genId !== genId)) throw new UserError('Essa cena não está mais disponível');
    visual().applyScene({
      id,
      html: g.candidate.html,
      name: g.candidate.name,
      prompt: g.prompt,
      provider: g.provider,
      model: g.model,
    });
    forget(g);
  }
  // App closing: every running generation stops (their folders go in run's finally).
  const stopAll = () => [...gens.keys()].forEach((id) => cancel({ id }));
  return { start, status, cancel, discard, apply, stopAll };
}

module.exports = {
  createSceneGenerator,
  titleOf,
  readGuide,
  keepOnlyScene,
  readScene,
  clampRounds,
  PREFIX,
  MAX_ROUNDS,
  DEFAULT_ROUNDS,
  VISION,
};
