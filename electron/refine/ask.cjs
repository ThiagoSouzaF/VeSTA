// Hidden chats for the work VeSTA does on its own (the automatic review and the tests of a refinement, the generation
// of a team's scene): a chat with `refineRun` set (out of Conversas, of the phone and of the memory), no memory, no
// skills, sent through the regular send flow.
//   ask(opts, text)        one turn: the answer comes back as text and the chat goes (mode read).
//   session(opts)          several turns in the same conversation (the CLI's session is resumed each turn):
//                          turn(text, { files, timeoutMs }) -> answer; cancel(); close(). `opts.workdir` runs it in a
//                          folder of its own and `opts.confine` lets it edit only there (ai/permissions.cjs).
// deps (tests): { send(ctx, args), installed(provider) }
const { UserError } = require('../app/errors.cjs');

const TURN_MS = 10 * 60 * 1000;
const CANCELLED = 'Cancelado.';

function createAsker(ctx, deps = {}) {
  const store = ctx.store;
  const send = deps.send || ((...a) => require('../chat/send.cjs').send(...a));
  const installed = deps.installed || ((p) => !!ctx.integrations?.[p]?.installed);
  const waiters = new Map(); // chat id -> { resolve, reject, timer }
  const drop = (id) => {
    const chats = store.state.chats;
    const i = chats.findIndex((c) => c.id === id);
    if (i >= 0) chats.splice(i, 1);
    ctx.attachments?.removeChat?.(id);
  };

  // opts: { provider, model, projectId, title, mode ('read'), workdir, confine, refine ({ kind, name | id }: the refine
  // tools are offered) }
  function session(opts) {
    if (!installed(opts.provider)) throw new UserError('A IA escolhida não está instalada (tela Conexões)');
    const chat = store.addChat({
      provider: opts.provider,
      model: opts.model || '',
      projectId: opts.projectId || null,
      mode: opts.mode || 'read',
      memory: false,
    });
    chat.title = opts.title || 'Refino';
    chat.refineRun = true;
    chat.skills = false;
    if (opts.refine) chat.refine = opts.refine;
    if (opts.workdir) chat.workdir = opts.workdir;
    if (opts.confine) chat.confine = true;
    let closed = false,
      cancelled = false;
    // files: absolute paths sent as the turn's attachments (images go as images to the AIs that take them).
    async function turn(text, { files = [], timeoutMs = TURN_MS } = {}) {
      if (closed || cancelled) throw new UserError(CANCELLED);
      const ids = files.map((f) => ctx.attachments.stagePath(f).id);
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
          waiters.delete(chat.id);
          ctx.stopChat?.(chat.id);
          reject(new UserError('A IA demorou demais para responder.'));
        }, timeoutMs);
        timer.unref?.();
        waiters.set(chat.id, { resolve, reject, timer });
        Promise.resolve()
          .then(() => send(ctx, { chatId: chat.id, text, ...(ids.length ? { attachments: ids } : {}) }))
          .catch((e) => {
            clearTimeout(timer);
            waiters.delete(chat.id);
            reject(e);
          });
      });
    }
    // Stops the running turn: its promise rejects at once with "Cancelado.".
    function cancel() {
      if (cancelled) return;
      cancelled = true;
      const w = waiters.get(chat.id);
      if (w) {
        waiters.delete(chat.id);
        clearTimeout(w.timer);
        w.reject(new UserError(CANCELLED));
      }
      ctx.stopChat?.(chat.id);
    }
    function close() {
      if (closed) return;
      closed = true;
      if (waiters.has(chat.id)) cancel();
      drop(chat.id);
      store.saveSoon?.();
    }
    return { chatId: chat.id, turn, cancel, close, cancelled: () => cancelled };
  }

  async function ask(opts, text, { timeoutMs = TURN_MS } = {}) {
    const s = session(opts);
    try {
      return await s.turn(text, { timeoutMs });
    } finally {
      s.close();
    }
  }
  function onChatDone({ chatId, status }) {
    const w = waiters.get(chatId);
    if (!w) return;
    waiters.delete(chatId);
    clearTimeout(w.timer);
    const chat = store.state.chats.find((c) => c.id === chatId);
    const reply = [...(chat?.messages || [])].reverse().find((m) => m.role === 'assistant');
    if (status === 'done' && reply) w.resolve(reply.text || '');
    else w.reject(new UserError(reply?.error || 'A IA parou antes de responder.'));
  }
  // Hidden chats left by a run the app closed in the middle.
  function recover() {
    const chats = store.state.chats;
    for (let i = chats.length - 1; i >= 0; i--) if (chats[i].refineRun) chats.splice(i, 1);
  }
  return { ask, session, onChatDone, recover };
}

// The first JSON value in an answer (a ```json block, or from the first { or [ to its last } or ]), or null.
function parseJson(text) {
  const src = String(text || '');
  const block = /```(?:json)?\s*\n([\s\S]*?)```/i.exec(src);
  const tries = block ? [block[1]] : [];
  // Whichever opens first is the value: a list of objects starts with "[", not with its first "{".
  const spans = [
    ['{', '}'],
    ['[', ']'],
  ]
    .map(([open, close]) => [src.indexOf(open), src.lastIndexOf(close)])
    .filter(([a, b]) => a >= 0 && b > a)
    .sort((x, y) => x[0] - y[0]);
  for (const [a, b] of spans) tries.push(src.slice(a, b + 1));
  for (const t of tries)
    try {
      return JSON.parse(t);
    } catch {}
  return null;
}

module.exports = { createAsker, parseJson, TURN_MS, CANCELLED };
