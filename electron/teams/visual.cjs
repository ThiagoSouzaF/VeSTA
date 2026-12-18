// The saved look of a team (Visual). Visual v3 (a free scene, shared/team-scene.cjs): a ready-made style (preset,
// nothing copied) or a scene of the team's own kept in ctx.teamScenes (<userData>/team-scenes/<teamId>.html), made
// by the AI in rounds (teams/scene-gen.cjs). A v1 art (scenery + SVG sprites) saved before keeps working: it can be
// switched off and on or removed, no longer generated.
// deps (tests): { now() }
const { UserError } = require('../app/errors.cjs');
const S = require('../shared/team-scene.cjs');

function createTeamVisual(ctx, deps = {}) {
  const store = ctx.store;
  const now = deps.now || Date.now;
  const find = (id) => {
    const t = (store.state.teams ||= []).find((x) => x.id === id);
    if (!t) throw new UserError('Equipe não encontrada');
    return t;
  };
  // A ready-made scene (no AI): saved at once; a scene file of the team's own goes.
  function applyPreset({ id, preset }) {
    const t = find(id);
    const p = S.presetOf(preset);
    if (!p) throw new UserError('Esse estilo não existe');
    t.visual = S.normalizeSceneVisual({
      version: S.VERSION,
      kind: S.KIND,
      preset: p.id,
      name: p.name,
      createdAt: now(),
    });
    ctx.teamScenes?.remove(id);
    store.save();
    ctx.sync?.();
  }
  // A scene of the team's own (the AI's, part 2): the file is written (atomically) before the team points at it.
  function applyScene({ id, html, name, prompt = '', provider = '', model = '' }) {
    const t = find(id);
    const check = S.validateScene(html);
    if (!check.ok) throw new UserError('Essa cena não passou na verificação: ' + check.errors.slice(0, 3).join('; '));
    if (!ctx.teamScenes) throw new UserError('O armazenamento das cenas não está pronto');
    ctx.teamScenes.write(id, html);
    const rev = (S.normalizeSceneVisual(t.visual)?.rev || 0) + 1;
    t.visual = S.normalizeSceneVisual({
      version: S.VERSION,
      kind: S.KIND,
      name,
      prompt,
      provider,
      model,
      createdAt: now(),
      rev,
    });
    store.save();
    ctx.sync?.();
  }
  function toggle({ id, enabled }) {
    const t = find(id);
    if (!t.visual) throw new UserError('Esta equipe ainda não tem um visual gerado');
    t.visual.enabled = !!enabled;
    store.save();
    ctx.sync?.();
  }
  function clear({ id }) {
    const t = find(id);
    delete t.visual;
    ctx.teamScenes?.remove(id);
    store.save();
    ctx.sync?.();
  }
  return { applyPreset, applyScene, toggle, clear };
}

module.exports = { createTeamVisual };
