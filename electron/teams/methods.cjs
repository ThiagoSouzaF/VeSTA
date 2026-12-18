// IPC surface of Equipes: thin wrappers over the team engine (created once the store is ready).
// deps (tests): { visual, sceneGen } replace the saved-look service and the scene generation.
const { createTeamVisual } = require('./visual.cjs');
const { createSceneGenerator } = require('./scene-gen.cjs');

function teamMethods(ctx, deps = {}) {
  const done = (fn) => async (args) => {
    await fn(args || {});
    return ctx.state();
  };
  let visualService = deps.visual;
  const visual = () => (visualService ||= createTeamVisual(ctx));
  let genService = deps.sceneGen;
  const gen = () => (genService ||= ctx.sceneGen || createSceneGenerator(ctx));
  return {
    teamCreate: (args) => ({ id: ctx.teams.create(args || {}), state: ctx.state() }),
    teamUpdate: done((a) => ctx.teams.update(a)),
    teamPlace: done((a) => ctx.teams.place(a)),
    // The team's own scene file goes with it.
    teamRemove: done(async (a) => {
      await ctx.teams.remove(a);
      gen().discard({ id: a.id });
      ctx.teamScenes?.remove(a.id);
    }),
    teamStart: done((a) => ctx.teams.start(a)),
    teamPause: done((a) => ctx.teams.pause(a)),
    teamStop: done((a) => ctx.teams.stopAll(a)),
    teamAnswer: done((a) => ctx.teams.answer(a)),
    teamSay: done((a) => ctx.teams.say(a)),
    teamMerge: async (args) => ({ ...(await ctx.teams.merge(args || {})), state: ctx.state() }),
    teamBranches: (args) => ctx.teams.branches(args || {}),
    // The look: preset (a ready-made scene) / toggle / clear change the saved one. The scene generation runs in rounds:
    // start returns at once (progress comes as team-scene-gen events and status), then apply or discard the candidate.
    teamSceneGenStart: (args) => ({ gen: gen().start(args || {}) }),
    teamSceneGenStatus: (args) => ({ gen: gen().status(args || {}) }),
    teamSceneGenCancel: (args) => ({ cancelled: gen().cancel(args || {}) }),
    teamSceneGenDiscard: (args) => ({ discarded: gen().discard(args || {}) }),
    teamSceneGenApply: done((a) => gen().apply(a)),
    teamVisualPreset: done((a) => visual().applyPreset(a)),
    teamVisualToggle: done((a) => visual().toggle(a)),
    teamVisualClear: done((a) => visual().clear(a)),
  };
}
module.exports = { teamMethods };
