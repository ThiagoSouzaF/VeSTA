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
    teamRemove: done((a) => ctx.teams.remove(a)),
    teamStart: done((a) => ctx.teams.start(a)),
    teamPause: done((a) => ctx.teams.pause(a)),
    teamStop: done((a) => ctx.teams.stopAll(a)),
    teamAnswer: done((a) => ctx.teams.answer(a)),
    teamSay: done((a) => ctx.teams.say(a)),
    teamMerge: async (args) => ({ ...(await ctx.teams.merge(args || {})), state: ctx.state() }),
    teamBranches: (args) => ctx.teams.branches(args || {}),
    // The generated look: generate returns a candidate to preview; apply/toggle/clear change the saved one.
    teamVisualGenerate: async (args) => ({ visual: await visual().generate(args || {}) }),
    teamVisualApply: done((a) => visual().apply(a)),
    teamVisualToggle: done((a) => visual().toggle(a)),
    teamVisualClear: done((a) => visual().clear(a)),
  };
}
module.exports = { teamMethods };
