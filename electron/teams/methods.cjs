// IPC surface of Equipes: thin wrappers over the team engine (created once the store is ready).
// deps (tests): { visual } replaces the generated-look service.
const { createTeamVisual } = require('./visual.cjs');

function teamMethods(ctx, deps = {}) {
  const done = (fn) => async (args) => {
    await fn(args || {});
    return ctx.state();
  };
  let visualService = deps.visual;
  const visual = () => (visualService ||= createTeamVisual(ctx));
  return {
    teamCreate: (args) => ({ id: ctx.teams.create(args || {}), state: ctx.state() }),
    teamUpdate: done((a) => ctx.teams.update(a)),
    teamPlace: done((a) => ctx.teams.place(a)),
    // The team's own scene file goes with it.
    teamRemove: done(async (a) => {
      await ctx.teams.remove(a);
      ctx.teamScenes?.remove(a.id);
    }),
    teamStart: done((a) => ctx.teams.start(a)),
    teamPause: done((a) => ctx.teams.pause(a)),
    teamStop: done((a) => ctx.teams.stopAll(a)),
    teamAnswer: done((a) => ctx.teams.answer(a)),
    teamSay: done((a) => ctx.teams.say(a)),
    teamMerge: async (args) => ({ ...(await ctx.teams.merge(args || {})), state: ctx.state() }),
    teamBranches: (args) => ctx.teams.branches(args || {}),
    // The look: generate returns a candidate (v1) to preview; apply / preset (a ready-made scene) / toggle / clear change
    // the saved one.
    teamVisualGenerate: async (args) => ({ visual: await visual().generate(args || {}) }),
    teamVisualApply: done((a) => visual().apply(a)),
    teamVisualPreset: done((a) => visual().applyPreset(a)),
    teamVisualToggle: done((a) => visual().toggle(a)),
    teamVisualClear: done((a) => visual().clear(a)),
  };
}
module.exports = { teamMethods };
