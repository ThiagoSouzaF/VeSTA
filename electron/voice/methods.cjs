// Voice for the renderer: status, installation of the local engine, removal and transcription of one recording.
const fs = require('node:fs'),
  path = require('node:path');
const { UserError } = require('../app/errors.cjs');
const { createVoiceEngine } = require('./engine.cjs');
const { createInstaller, ASSETS, MODEL_IDS } = require('./install.cjs');

function voiceMethods(ctx) {
  // Built on first use: the folder comes from the app, which some tests replace with a stand-in.
  let parts = null;
  const get = () =>
    (parts ||= (() => {
      const dir = path.join(ctx.app.getPath('userData'), 'voice');
      return {
        dir,
        engine: createVoiceEngine({ dir, isPackaged: ctx.app.isPackaged }),
        installer: createInstaller({ dir, emit: (e) => ctx.emit(e) }),
      };
    })());
  const models = MODEL_IDS.map((id) => ({
    id,
    label: ASSETS.models[id].label,
    note: ASSETS.models[id].note,
    size: ASSETS.models[id].size,
  }));
  return {
    voiceStatus: () => ({ ...get().engine.status(), installing: get().installer.busy(), models }),
    voiceInstall: async ({ model = 'base' } = {}) => {
      if (!MODEL_IDS.includes(model)) throw new UserError('Modelo desconhecido.');
      await get().installer.install(model);
      return { ...get().engine.status(), installing: false, models };
    },
    voiceRemove: () => {
      const { dir, engine, installer } = get();
      if (installer.busy()) throw new UserError('Aguarde a instalação terminar.');
      fs.rmSync(dir, { recursive: true, force: true });
      return { ...engine.status(), installing: false, models };
    },
    voiceTranscribe: ({ wav, lang }) => get().engine.transcribe({ wav, lang }),
  };
}
module.exports = { voiceMethods };
