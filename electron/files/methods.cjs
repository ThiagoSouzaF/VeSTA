// IPC surface of the project file viewer/editor. The root is never taken from the renderer: it is the folder the
// conversation runs in (ctx.workdir), found by chat id. The phone does not get these methods.
const { UserError } = require('../app/errors.cjs');
const { listDir } = require('./tree.cjs');
const { readFile, writeFile } = require('./io.cjs');
const { createPreviewStore } = require('./preview.cjs');

function fileMethods(ctx) {
  // Documents parked for the script-enabled HTML preview (vesta-preview://, files/preview.cjs).
  ctx.filePreviews = createPreviewStore();
  const chatOf = (chatId) => {
    const chat = ctx.store.state.chats.find((c) => c.id === chatId);
    if (!chat) throw new UserError('Conversa não encontrada');
    return chat;
  };
  // Only a conversation tied to a project (or a team worktree) has a folder to show; the personal space has none.
  const rootOf = (chatId) => {
    const chat = chatOf(chatId);
    if (!chat.projectId && !chat.workdir) return null;
    return ctx.workdir(chat);
  };
  const needRoot = (chatId) => {
    const root = rootOf(chatId);
    if (!root) throw new UserError('Esta conversa não tem uma pasta de projeto');
    return root;
  };
  return {
    filesList: async ({ chatId, dir } = {}) => {
      const root = rootOf(chatId);
      if (!root) return { noProject: true, path: '', entries: [], truncated: false, total: 0 };
      return listDir(root, dir || '');
    },
    fileRead: async ({ chatId, path } = {}) => readFile(needRoot(chatId), path),
    // Parks an HTML document and answers the URL the sandboxed preview frame loads. Nothing is read from disk.
    filePreview: ({ html } = {}) => {
      if (typeof html !== 'string') throw new UserError('Documento inválido');
      return { url: ctx.filePreviews.url(ctx.filePreviews.add(html)) };
    },
    fileWrite: async ({ chatId, path, text, mtime } = {}) => writeFile(needRoot(chatId), path, text, mtime ?? null),
  };
}
module.exports = { fileMethods };
