// Every renderer-callable operation. The IPC handler dispatches into this object; the phone reaches the subset in
// remote/allowlist.cjs. Each domain lives in its own *-methods module.
const { discover } = require('../ai/integrations.cjs');
const { questMethods } = require('../quests/methods.cjs');
const { attachmentMethods } = require('../attachments/methods.cjs');
const { backupMethods } = require('../backup/methods.cjs');
const { chatMethods } = require('../chat/chat-methods.cjs');
const { memoryMethods } = require('../memory/memory-methods.cjs');
const { projectMethods } = require('./project-methods.cjs');
const { settingsMethods, clampFontScale } = require('./settings-methods.cjs');
const { systemMethods } = require('./system-methods.cjs');
const { skillMethods } = require('../skills/methods.cjs');
const { skillSystemMethods } = require('../systems/methods.cjs');
const { agentMethods } = require('../agents/methods.cjs');
const { refineMethods } = require('../refine/methods.cjs');
const { teamMethods } = require('../teams/methods.cjs');
const { placeMethods } = require('../places/methods.cjs');
const { voiceMethods } = require('../voice/methods.cjs');
const { fileMethods } = require('../files/methods.cjs');
function createMethods(ctx) {
  return {
    // The first call after the opening reuses the integrations probed while the splash was up.
    bootstrap: async () => {
      const probing = ctx.bootDiscovery;
      ctx.bootDiscovery = null;
      return {
        state: ctx.state(),
        integrations: await (probing || discover(ctx)),
        dataDir: ctx.app.getPath('userData'),
      };
    },
    refreshConnections: () => discover(ctx),
    ...chatMethods(ctx),
    ...questMethods(ctx),
    ...attachmentMethods(ctx),
    ...backupMethods(ctx),
    ...projectMethods(ctx),
    ...settingsMethods(ctx),
    ...memoryMethods(ctx),
    ...systemMethods(ctx),
    ...skillMethods(ctx),
    ...skillSystemMethods(ctx),
    ...agentMethods(ctx),
    ...refineMethods(ctx),
    ...teamMethods(ctx),
    ...placeMethods(ctx),
    ...voiceMethods(ctx),
    ...fileMethods(ctx),
  };
}
module.exports = { createMethods, clampFontScale };
