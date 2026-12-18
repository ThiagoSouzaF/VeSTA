const { randomUUID } = require('node:crypto');
const { childEnv } = require('../app/privacy.cjs');
const { UserError } = require('../app/errors.cjs');
const providers = require('../ai/providers.cjs');
const usage = require('../ai/usage.cjs');
const { redact } = require('../memory/redact.cjs');
const { PRODUCER } = require('../memory/protocol.cjs');
const drivers = require('../ai/drivers.cjs');
const { authEnv } = require('../ai/auth-env.cjs');
const tasks = require('../shared/tasks.cjs');
const A = require('../attachments/rules.cjs');
const follow = require('./follow.cjs');
const turnContext = require('./turn-context.cjs');
const SY = require('../shared/systems.cjs');
const { confinedAnswer } = require('../ai/permissions.cjs');

const newAssistant = (chat, extra = {}) => ({
  id: randomUUID(),
  role: 'assistant',
  text: '',
  createdAt: Date.now(),
  activities: [],
  subagents: [],
  status: 'running',
  provider: chat.provider,
  model: chat.model || '',
  ...extra,
});
const MAX_SESSION_MESSAGES = 30;

// One conversation turn. `ctx` carries store, jobs, bus, memory, permissions, integrations and the shared helpers.
//
// A Claude process can outlive its turn ("following": background commands still running). The `session` object below
// belongs to that process, not to one message: every turn it runs (the one asked here, the ones the CLI starts by
// itself when a task finishes, the ones the user types while it follows) ends in `conclude`.
// brief (main process only, never from the screen): { text, note } the AI receives in place of `text`, which is what
// the chat shows (a refinement chat's first message carries its whole context this way).
async function send(ctx, { chatId, text, attachments: ids, brief }) {
  const { store, jobs, memory, permissions, app, bounded, emit, sync, state } = ctx;
  const chat = store.chat(chatId);
  text = bounded(text, 50000).trim();
  ids = (Array.isArray(ids) ? ids : []).map((a) => String(a?.id ?? a));
  if (!text && !ids.length) throw new UserError('Digite uma mensagem');
  if (jobs.has(chatId)) throw new UserError('Este chat já está respondendo');
  // A Skill System on: its budget runs from the first turn; once over, the chat waits for a new budget or for it off.
  const sysOn = ctx.systems?.active(chat) ? chat.system : null;
  if (sysOn) {
    const why = SY.over(sysOn);
    if (why) throw new UserError(SY.OVER_TEXT[why] + ' Aumente o orçamento ou desligue o sistema.');
    sysOn.startedAt ||= Date.now();
    delete sysOn.over;
  }
  // A process that is following this chat takes the message itself: same session, same background tasks.
  let resume = ctx.follows?.get(chatId) || null;
  if (resume && !(resume.run?.following && resume.run.following())) {
    ctx.follows.drop(chatId);
    resume = null;
  }
  const exe = ctx.integrations[chat.provider]?.exe || providers.locate(chat.provider);
  if (!exe) throw new UserError('Instale ou configure ' + chat.provider + ' na tela Conexões');
  const cwd = ctx.workdir(chat);
  // Staged files move into this chat's folder only now that the turn will really start.
  const atts = ids.length ? ctx.attachments.commit(chatId, ids) : [];
  // "/nome" of VeSTA skills anywhere in the message: the AI receives the request and then each skill; the chat shows
  // what the person typed.
  const slash = (brief?.text && brief) || ctx.skills?.expand(chat, text) || null;
  const asked = slash ? slash.text : text;
  const task = resume ? resume.task : { run: null, cancelled: false, assistant: null };
  task.cancelled = false;
  jobs.set(chatId, task);
  const user = {
    id: randomUUID(),
    role: 'user',
    text,
    createdAt: Date.now(),
    ...(atts.length ? { attachments: atts } : {}),
    ...(slash?.skills?.length ? { skills: slash.skills } : {}),
  };
  const assistant = newAssistant(chat);
  for (const note of slash?.notes || (slash?.note ? [slash.note] : [])) assistant.activities.push(note);
  task.assistant = assistant;
  chat.messages.push(user, assistant);
  if (chat.title === 'Novo chat') chat.title = (text || atts[0]?.name || 'Anexos').replace(/\s+/g, ' ').slice(0, 55);
  chat.updatedAt = Date.now();
  delete chat.notice;
  if (resume) ctx.follows.drop(chatId);
  store.saveSoon();
  sync();

  // ---- The session of this process -------------------------------------------------------------------------------
  const session = resume || {
    chatId,
    task,
    run: null,
    parse: null,
    phase: 'turn', // 'turn' | 'following' | 'closed'
    providerError: '',
    userText: text,
    tasks: [],
    messages: [],
    cleanup: () => {},
  };
  session.userText = text;
  session.providerError = '';
  session.phase = 'turn';
  session.messages.push(assistant);
  if (session.messages.length > MAX_SESSION_MESSAGES) session.messages.shift();

  // Where an event of the parser belongs: the running message, or the older one that started that task.
  const targetOf = (event) => {
    const cur = task.assistant,
      key = event.type === 'activity' ? event.id : event.toolUseId;
    if (!key) return cur;
    const has = (m) => m.activities?.some((a) => a.id === key) || m.subagents?.some((s) => s.toolUseId === key);
    if (has(cur)) return cur;
    for (let i = session.messages.length - 1; i >= 0; i--) if (has(session.messages[i])) return session.messages[i];
    return cur;
  };
  let persistTimer = null;
  const persistSoon = () => {
    clearTimeout(persistTimer);
    persistTimer = setTimeout(() => {
      store.saveSoon();
      sync();
    }, 400);
    persistTimer.unref?.();
  };
  // Where a memory page written by an agent came from (the Memória screen shows it next to the profile entries).
  const noteProfileWrite = (event) => {
    if (event.scope !== 'profile' || !event.path) return;
    const key = ('profile/' + String(event.path).replace(/^profile\//, '')).slice(0, 300);
    const meta = (store.state.profileMeta ||= {});
    meta[key] = {
      provider: chat.provider,
      chatId,
      chatTitle: chat.title,
      at: Date.now(),
      ...(event.body ? { body: String(event.body).slice(0, 600) } : {}),
    };
    persistSoon();
  };
  const route = (event) => {
    const a = task.assistant;
    if (event.type === 'session') chat.sessionId = event.sessionId;
    if (event.type === 'text') {
      a.text += event.text;
      emit({ type: 'text', chatId, messageId: a.id, text: event.text });
    }
    if (event.type === 'activity' || event.type === 'subagent') {
      const m = targetOf(event);
      emit({ ...providers.applyToMessage(m, event), chatId });
      // A task of an older message finished while no turn is running: keep it on disk.
      if (m !== a || session.phase === 'following') persistSoon();
    }
    if (event.type === 'usage' && usage.recordRateLimit(store.state.usage, event)) {
      store.saveSoon();
      sync();
    }
    // The answer keeps its own tokens (shown under it and added up for the chat); the day counts one answer.
    if (event.type === 'cost') {
      usage.recordCost(store.state.usage, event, Date.now(), { turn: !a.usage });
      a.usage = usage.addTokens(a.usage, event);
      // The system's budget counts the new tokens (the cache the AI rereads is left out).
      if (sysOn) {
        sysOn.tokens = (sysOn.tokens || 0) + (Number(event.inputTokens) || 0) + (Number(event.outputTokens) || 0);
        if (SY.over(sysOn) === 'tokens') budgetStop('tokens');
      }
    }
    if (event.type === 'provider-error') session.providerError = event.message;
    if (event.type === 'memory-write') noteProfileWrite(event);
    if (event.type === 'tasks') {
      session.tasks = event.tasks;
      if (session.phase === 'following') sync();
    }
  };

  // The budget ran out mid-turn: the answer stops here, the chat says why.
  function budgetStop(why) {
    if (task.cancelled || !jobs.has(chatId)) return;
    sysOn.over = why;
    ctx.stopChat(chatId);
  }
  // ---- End of a turn ----------------------------------------------------------------------------------------------
  // The state change is synchronous (so a turn the CLI starts right after cannot land on the old message); the memory
  // bookkeeping that follows is awaited only by the returned promise.
  function conclude({ code = 0, stderr = '', error = null, following: wantFollow = false } = {}) {
    const a = task.assistant;
    clearTimeout(task.budgetTimer);
    const auto = !!a.auto;
    let following = false;
    try {
      if (error) throw error;
      permissions.cancelChat(chatId, 'expired');
      if (session.parse) a.text = session.parse.text;
      following = wantFollow && !task.cancelled && code === 0 && !session.providerError;
      const keep = following ? new Set(session.tasks.map((t) => t.taskId)) : null;
      tasks.settleMessage(a, task.cancelled ? 'stopped' : code !== 0 ? 'error' : 'done', { keep });
      if (task.cancelled) {
        a.status = 'cancelled';
      } else if (code !== 0 || session.providerError) {
        throw new Error(session.providerError || redact(stderr) || 'A IA encerrou com código ' + code);
      } else if (!a.text && !auto) {
        throw new Error('A IA encerrou sem retornar texto. Confira o login e o modelo na tela Conexões.');
      } else {
        a.status = 'done';
        chat.handoffPending = false;
      }
    } catch (e) {
      following = false;
      if (chat.handoffPending) chat.sessionId = null;
      a.status = task.cancelled ? 'cancelled' : 'error';
      tasks.settleMessage(a, task.cancelled ? 'stopped' : 'error');
      a.error = bounded(redact(e.message), 4000);
    }
    if (chat.handoffPending && a.status !== 'done') chat.sessionId = null;
    // The turn failed or was stopped but the process is still waiting: it cannot keep following.
    if (wantFollow && !following) session.run?.stopFollowing?.();
    jobs.delete(chatId);
    if (following) {
      session.phase = 'following';
      ctx.follows.add(chatId, session);
    } else {
      session.phase = 'closed';
      session.cleanup();
      tasks.detachRunning?.(chat);
    }
    ctx.memorySessions?.turnEnd(chat, a).catch(() => {});
    store.saveSoon();
    sync();
    // Lets other parts of the main process (quests) react to the end of a turn without coupling to this function.
    emit({ type: 'chat-done', chatId, status: a.status });
    return captureRaw(a, auto);
  }
  // Legacy raw capture (one page per answer), off unless the preference is on.
  async function captureRaw(a, auto) {
    if (
      a.status !== 'done' ||
      auto ||
      !(store.state.settings.memoryEnabled && store.state.settings.captureRaw && chat.memory)
    )
      return;
    const note = {
      id: randomUUID(),
      path: 'conversas/' + chat.id + '/' + a.id + '.md',
      title: chat.title,
      kind: 'session',
      projectId: chat.projectId,
      chatId: chat.id,
      body: redact(
        'Usuário:\n' + session.userText.slice(0, 6000) + '\n\n' + chat.provider + ':\n' + a.text.slice(0, 10000)
      ),
      createdAt: Date.now(),
    };
    try {
      await memory.write(note);
      store.state.memories.unshift(note);
      a.memorySaved = true;
    } catch (e) {
      a.activities.push({ label: 'Não foi possível salvar a memória', detail: e.message });
    }
    store.saveSoon();
    sync();
  }
  // The CLI started a turn on its own (a background command finished) or VeSTA nudged it: a new assistant message.
  function startAuto({ nudged = false } = {}) {
    const a = newAssistant(chat, { auto: nudged ? 'nudge' : 'background' });
    ctx.follows.drop(chatId);
    session.phase = 'turn';
    session.userText = '';
    session.providerError = '';
    task.cancelled = false;
    task.assistant = a;
    session.messages.push(a);
    if (session.messages.length > MAX_SESSION_MESSAGES) session.messages.shift();
    jobs.set(chatId, task);
    chat.messages.push(a);
    chat.updatedAt = Date.now();
    store.saveSoon();
    sync();
  }
  // The process ended by itself: the turn that was running concludes; a follower is simply over.
  function onExit(res) {
    if (session.phase === 'turn') return conclude(res);
    if (session.phase === 'following') ctx.endFollowing?.(chatId, 'ended');
  }

  // The renderer gets a response immediately; each chat owns its subprocess and native session id.
  if (resume) {
    (async () => {
      try {
        ctx.memorySessions?.turnStart(chat, text || atts.map((a) => a.name).join(', ')).catch(() => {});
        const body = A.promptWith(chat.provider, asked || 'Veja os anexos desta mensagem.', atts);
        if (!session.run.sendUser(body, atts)) throw new Error('O acompanhamento já tinha terminado. Envie de novo.');
      } catch (e) {
        conclude({ error: e });
      }
    })();
    return state();
  }
  (async () => {
    try {
      // Independent: the memory context and the MCP endpoints are prepared together, not one after the other.
      const [context, servers] = await Promise.all([
        turnContext.memoryContext(ctx, chat, text, assistant),
        turnContext.toolServers(ctx, chat, assistant),
      ]);
      if (task.cancelled) throw new Error('Resposta interrompida');
      // The conversation is also an AI Memory session (consolidated when it goes idle). Not awaited: the answer never
      // waits for the memory server; the per-chat queue keeps the prompt ahead of the turn end, and failures land in
      // the Memória status.
      ctx.memorySessions?.turnStart(chat, text || atts.map((a) => a.name).join(', ')).catch(() => {});
      const intro = turnContext.preamble(ctx, chat, { servers, context, assistant });
      const { prompt, cleanup } = turnContext.promptFor(chat, { text: asked, atts, intro, cwd });
      session.cleanup = cleanup;
      const system = ctx.systems?.active(chat);
      const attachDir = [ctx.attachments?.dirOf(chatId), system && ctx.systems.lib.dir(system.id)].filter(Boolean);
      const spec = providers.command(chat, exe, servers.endpoint, { attachDir, extra: servers.extra });
      // VeSTA is the producer of this conversation's memory events: the agent's own hooks (if any) stay out of it.
      const env = childEnv({ ...spec.env, ...authEnv(chat.provider), AI_MEMORY_CAPTURE_OWNER: PRODUCER });
      delete env.ELECTRON_RUN_AS_NODE;
      // A Skill System VeSTA ships: its commands on PATH, its settings and the judge it calls (systems/runtime.cjs).
      if (system) ctx.systems.chatEnv(chat, env);
      session.parse = providers.parser(chat.provider, route);
      // Permission requests (the agent's and its subagents') wait for the user's answer in the chat; a confined hidden
      // chat answers them itself (only its folder's scene.html can be written).
      const run = drivers.start(chat.provider, spec, {
        cwd,
        env,
        prompt,
        attachments: atts,
        parse: session.parse,
        version: app.getVersion(),
        ask: (request) =>
          chat.confine ? Promise.resolve(confinedAnswer(cwd, request)) : permissions.ask(chatId, request),
        // Following (Claude): the process stays alive while background commands run.
        follow: {
          allow: (list) =>
            follow.shouldFollow({ tasks: list, count: ctx.follows.size, settings: store.state.settings }),
          nudgeMs: ctx.followNudgeMs ?? follow.NUDGE_MS,
          nudgeText: follow.nudgeText,
        },
        onFollow: (list) => {
          session.tasks = list;
          conclude({ following: true });
        },
        onAutoTurn: (info) => startAuto(info),
        onTasks: (list) => {
          session.tasks = list;
          if (session.phase === 'following') sync();
        },
      });
      session.run = task.run = run;
      if (sysOn && Number.isFinite(SY.msLeft(sysOn)))
        task.budgetTimer = setTimeout(() => budgetStop('minutes'), SY.msLeft(sysOn));
      if (task.cancelled) run.stop();
      run.done.then(onExit);
    } catch (e) {
      session.phase = 'turn';
      await conclude({ error: e });
    }
  })();
  return state();
}
module.exports = { send };
