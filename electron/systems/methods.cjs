// IPC surface of Skill Systems (Skills → Sistemas): thin wrappers over systems/engine.cjs. Changes answer with the
// new state. kind 'folder' opens the dialog here: the screen never sends a path of its own.
function skillSystemMethods(ctx) {
  const Y = () => ctx.systems;
  const withState = (fn) => async (args) => ({ result: await fn(args || {}), state: ctx.state() });
  return {
    systemsFound: () => Y().found(),
    systemsScan: async (args = {}) => {
      if (args.kind === 'folder') {
        const r = await ctx.dialog.showOpenDialog(ctx.win, {
          title: 'Escolher a pasta do sistema (o repositório clonado ou a pasta das skills)',
          properties: ['openDirectory'],
        });
        if (r.canceled || !r.filePaths[0]) return null;
        return Y().scan({ kind: 'folder', path: r.filePaths[0] });
      }
      if (!['github', 'found'].includes(args.kind)) return null;
      return Y().scan({ kind: args.kind, url: args.url, key: args.key });
    },
    systemsInstall: withState((a) => Y().install(a)),
    systemsSet: withState((a) => Y().set(a)),
    systemsRemove: withState((a) => Y().remove(a)),
    systemsRead: (a = {}) => Y().read(a),
    // A system on in a chat (with its budget) or off: { chatId, id?, budget? }.
    systemsUse: withState((a) => Y().use(a)),
  };
}
module.exports = { skillSystemMethods };
