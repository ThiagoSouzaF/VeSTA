// Agent Mode in the main process: keeps state.agents, wakes them on their schedule and runs each time in a chat of its
// own (agentId set, outside Conversas) through the regular send flow, so memory, skills and permissions are the ones
// every chat has. A finished turn ('chat-done' on the bus) closes the run with a one-line summary, unless:
// - its verdict is partial or failed: another turn in the same chat asks to fix it (up to A.MAX_ATTEMPTS turns);
// - it is ok and the agent has criteria ("Pronto quando"): a fresh read-only chat checks them first, and a failed
//   check is one more turn of the loop.
// A run that still ends with a problem is tried again sooner (A.retryAt). What the agent learns (its "Lição:" lines, a
// "Pedido sugerido:", "Critério sugerido:") waits for the person's yes, except the lessons of a run that solved a problem.
// deps (tests): { send(ctx, args), now(), installed(provider), skill(name) -> { name, body } | null, setInterval,
//                 clearInterval }
const path = require('node:path');
const { randomUUID } = require('node:crypto');
const { UserError } = require('../app/errors.cjs');
const { redact } = require('../memory/redact.cjs');
const A = require('../shared/agents.cjs');
const R = require('../shared/refine.cjs');
const { clock } = require('../util/clock.cjs');
const { makeCopy } = require('../util/judge-copy.cjs');

const TICK_MS = 30000;

function createAgentEngine(ctx, deps = {}) {
  const store = ctx.store;
  const send = deps.send || ((...a) => require('../chat/send.cjs').send(...a));
  const now = deps.now || Date.now;
  const installed = deps.installed || ((p) => !!ctx.integrations?.[p]?.installed);
  // The disposable copy the check works in (deps.copy in tests) and the folder of an agent without a project.
  const copyOf = deps.copy || makeCopy;
  const workspace = deps.workspace || (() => ctx.app && path.join(ctx.app.getPath('userData'), 'workspace'));
  const copies = new Map(); // runId -> copy of the check still running
  const dropCopy = (run) => {
    const c = copies.get(run.id);
    copies.delete(run.id);
    try {
      c?.remove();
    } catch {}
  };
  // The agent's own skills, whole; one removed or turned off in the library is left out.
  const skill = deps.skill || ((name) => ctx.skills?.inline(name) || null);
  const agents = () => (store.state.agents ||= []);
  const find = (id) => {
    const a = agents().find((x) => x.id === id);
    if (!a) throw new UserError('Agent não encontrado');
    return a;
  };
  const commit = () => {
    store.save();
    ctx.sync?.();
  };
  // What the agent was before a change of its task or lessons, kept so it can come back (Refinar → Versões).
  const keepVersion = (a, note) => {
    a.versions = R.pushVersion(
      a.versions,
      { note, prompt: a.prompt, lessons: A.keptLessons(a).map((l) => l.text) },
      now()
    ).list;
  };
  const schedule = (a) => {
    const at = a.enabled ? A.nextRun(a.schedule, now()) : null;
    a.retryAt = A.retryAt(a);
    a.nextRunAt = a.retryAt && (!at || a.retryAt < at) ? a.retryAt : at;
  };

  // ---- Editing ---------------------------------------------------------------------------------------------------
  function create(input) {
    const a = A.normalizeAgent(input);
    Object.assign(a, { id: randomUUID(), runs: [], unseen: 0, createdAt: now(), updatedAt: now() });
    schedule(a);
    agents().unshift(a);
    commit();
    return a.id;
  }
  function update({ id, ...input }) {
    const prev = find(id);
    const a = A.normalizeAgent({ ...prev, ...input }, prev);
    if (a.prompt !== prev.prompt) keepVersion(a, 'Editado à mão');
    a.updatedAt = now();
    schedule(a);
    agents()[agents().indexOf(prev)] = a;
    commit();
  }
  function toggle({ id, enabled }) {
    const a = find(id);
    a.enabled = !!enabled;
    schedule(a);
    commit();
  }
  // The agent goes; the chats of its runs come back to Conversas (nothing becomes unreachable).
  function remove({ id }) {
    const a = find(id);
    if (A.isRunning(a)) throw new UserError('Espere o agent terminar ou pare a execução antes de apagar');
    ctx.places?.forget(a);
    store.state.agents = agents().filter((x) => x !== a);
    for (const c of store.state.chats) if (c.agentId === id) delete c.agentId;
    commit();
  }
  // The person's word on what the agent learned: keep, drop, or a lesson of their own (kept at once). A dropped lesson
  // stays hidden as 'dropped', so the agent does not propose it again; the person can still write it themselves.
  function lesson({ id, lessonId, action, text }) {
    const a = find(id);
    const lessons = (a.lessons ||= []);
    if (action === 'add') {
      const t = String(text || '')
        .replace(/\s+/g, ' ')
        .trim()
        .slice(0, 240);
      if (!t) throw new UserError('Escreva a lição');
      const same = lessons.find((l) => A.sameLesson(l.text, t));
      if (same && same.status !== 'dropped') throw new UserError('O agent já tem esta lição');
      a.lessons = lessons.filter((l) => l !== same);
      a.lessons.unshift({ id: randomUUID(), text: t, status: 'kept', from: 'person', at: now(), runId: null });
    } else {
      const l = lessons.find((x) => x.id === lessonId);
      if (!l) throw new UserError('Lição não encontrada');
      if (action === 'keep') l.status = 'kept';
      else if (action === 'drop') Object.assign(l, { status: 'dropped', at: now() });
      else throw new UserError('Ação inválida');
    }
    commit();
  }
  // A suggested task replaces the prompt only on a yes; either way the suggestion goes.
  function suggestion({ id, accept }) {
    const a = find(id);
    if (!a.suggestion) return;
    if (accept) {
      keepVersion(a, 'Antes do pedido sugerido');
      Object.assign(a, { prompt: A.normalizeAgent({ ...a, prompt: a.suggestion.text }).prompt, updatedAt: now() });
    }
    a.suggestion = null;
    commit();
  }
  // Criteria the agent proposed: used on a yes; either way the proposal goes.
  function criteria({ id, accept }) {
    const a = find(id);
    if (!a.criteriaSuggestion) return;
    if (accept) Object.assign(a, { criteria: A.normalizeCriteria(a.criteriaSuggestion.items), updatedAt: now() });
    a.criteriaSuggestion = null;
    commit();
  }
  function seen() {
    for (const a of agents()) a.unseen = 0;
    commit();
  }

  // ---- Running ---------------------------------------------------------------------------------------------------
  function start(a, trigger) {
    if (A.isRunning(a)) throw new UserError('Este agent já está rodando');
    if (!installed(a.provider)) throw new UserError('A IA deste agent não está instalada (tela Conexões)');
    const project = a.projectId ? store.state.projects.find((p) => p.id === a.projectId) : null;
    const chat = store.addChat({
      provider: a.provider,
      model: a.model,
      projectId: project ? project.id : null,
      mode: a.mode,
      memory: a.memory,
    });
    const at = now();
    chat.title = (
      a.name +
      ' · ' +
      new Date(at).toLocaleString('pt-BR', { dateStyle: 'short', timeStyle: 'short' })
    ).slice(0, 100);
    chat.agentId = a.id;
    if (!a.skills) chat.skills = false;
    const run = {
      id: randomUUID(),
      at,
      endedAt: null,
      trigger,
      status: 'running',
      chatId: chat.id,
      summary: '',
      error: '',
    };
    a.runs = [run, ...(a.runs || [])].slice(0, A.MAX_RUNS);
    a.lastRunAt = at;
    schedule(a);
    commit();
    const skills = (a.skillNames || []).map(skill).filter(Boolean);
    const text = A.buildPrompt(a, { now: at, projectName: project?.name || '', skills });
    Promise.resolve()
      .then(() => send(ctx, { chatId: chat.id, text }))
      // The turn never started (no CLI, project folder gone...): there will be no 'chat-done'.
      .catch((e) => finish(a.id, run.id, 'error', '', e.message));
    return run.id;
  }
  // Installed in a place, it runs there (places/engine.cjs; then the answer is a promise, maybe over SSH); the diary
  // gets the run when it ends.
  function runNow({ id }) {
    if (A.installedSomewhere(find(id)))
      return ctx.places.runNow({ agentId: id }).then((r) => ({ runId: null, chatId: null, ...r }));
    return { runId: start(find(id), 'manual'), chatId: find(id).runs[0].chatId };
  }
  // A run that happened in a place, read from its folder: into the diary in time order, its lessons pending as usual.
  function importRun(agentId, rec, place) {
    const a = agents().find((x) => x.id === agentId);
    if (!a || (a.runs || []).some((r) => r.id === rec.id)) return false;
    // The verdict is read again here, so runs of an older runner (that did not know it) count the same way.
    const o = rec.status === 'ok' ? A.outcomeOf(rec.text || '') : { status: 'error', error: rec.error };
    const run = {
      id: rec.id,
      at: rec.at,
      endedAt: rec.endedAt,
      trigger: rec.trigger === 'manual' ? 'manual' : 'schedule',
      status: o.status,
      ...(o.verdict && { verdict: o.verdict }),
      chatId: null,
      summary: A.summaryOf(rec.summary || ''),
      error: o.error ? redact(String(o.error)).slice(0, 400) : '',
      place,
      usage: rec.usage || null,
    };
    if (rec.attempts > 1) run.attempts = rec.attempts;
    if (rec.check) run.check = rec.check;
    a.runs = [...(a.runs || []), run].sort((x, y) => y.at - x.at).slice(0, A.MAX_RUNS);
    if (rec.status === 'ok' && rec.text) learn(a, String(rec.text), run.id, 'place');
    // Lessons of the earlier turns of its correction loop.
    for (const l of rec.status === 'ok' ? rec.lessons || [] : []) learn(a, 'Lição: ' + l, run.id, 'place');
    if (run.status === 'ok') keepFixed(a, run);
    a.lastRunAt = Math.max(a.lastRunAt || 0, run.at);
    a.unseen = (a.unseen || 0) + 1;
    return true;
  }
  // "Lição:" lines become pending lessons (once each) and a "Pedido sugerido:" waits for a yes. Only kept lessons
  // reach the next runs (A.buildPrompt).
  function learn(a, text, runId, from) {
    const lessons = (a.lessons ||= []);
    for (const t of A.lessonsOf(text))
      if (!lessons.some((l) => A.sameLesson(l.text, t)))
        lessons.unshift({ id: randomUUID(), text: redact(t), status: 'pending', from, at: now(), runId });
    // Over the limit the oldest dropped ones go first (forgetting them only lets them be proposed again), then the
    // oldest pending ones; kept ones only when nothing else is left.
    while (lessons.length > A.MAX_LESSONS) {
      const statuses = lessons.map((l) => l.status);
      const i = [statuses.lastIndexOf('dropped'), statuses.lastIndexOf('pending')].find((x) => x >= 0);
      lessons.splice(i ?? lessons.length - 1, 1);
    }
    const suggested = A.suggestionOf(text);
    if (suggested && suggested !== a.prompt) a.suggestion = { text: redact(suggested), at: now(), runId };
    const items = a.criteria?.length ? [] : A.criteriaOf(text);
    if (items.length) a.criteriaSuggestion = { items: items.map(redact), at: now(), runId };
  }
  // The pending lessons of a run that solved a problem count at once ('fixed'); the person can still drop them.
  function keepFixed(a, run) {
    const runs = a.runs || [];
    const previous = runs[runs.indexOf(run) + 1];
    if (!A.solvedProblem(run, previous)) return;
    for (const l of a.lessons || [])
      if (l.runId === run.id && l.status === 'pending') Object.assign(l, { status: 'kept', from: 'fixed' });
  }
  // extra: { verdict, check, stopped } of the run.
  function finish(agentId, runId, status, summary, error = '', extra = {}) {
    const a = agents().find((x) => x.id === agentId);
    const run = a?.runs?.find((r) => r.id === runId);
    if (!run || run.status !== 'running') return;
    dropCopy(run);
    if (summary) learn(a, summary, runId, 'run');
    delete run.phase;
    Object.assign(run, {
      status,
      endedAt: now(),
      summary: A.summaryOf(summary),
      error: error ? redact(String(error)).slice(0, 400) : '',
    });
    for (const [k, v] of Object.entries(extra)) if (v) run[k] = v;
    if (status === 'ok') keepFixed(a, run);
    a.unseen = (a.unseen || 0) + 1;
    schedule(a);
    commit();
  }
  // One more turn of the correction loop, in the run's own chat.
  function retry(a, run, reason, check) {
    run.attempts = (run.attempts || 1) + 1;
    delete run.phase;
    commit();
    Promise.resolve()
      .then(() => send(ctx, { chatId: run.chatId, text: A.retryPrompt({ reason, attempt: run.attempts, check }) }))
      .catch((e) => finish(a.id, run.id, 'error', '', e.message));
  }
  // The independent check: a fresh chat (no memory of the work), read-only, the lighter model; hidden like the run's.
  // The check works in a disposable copy of the agent's folder with full access, so it can run and open what the
  // person would; when the copy cannot be made (too big, no folder) it only reads the real one.
  function startCheck(a, run, answer) {
    const project = a.projectId ? store.state.projects.find((p) => p.id === a.projectId) : null;
    let copy = null;
    try {
      const src = project?.path || workspace();
      if (src) copy = copyOf(src);
    } catch {}
    if (copy) copies.set(run.id, copy);
    const chat = store.addChat({
      provider: a.provider,
      model: A.checkModel(a),
      projectId: project ? project.id : null,
      mode: copy ? 'edit' : 'read',
      memory: a.memory,
    });
    Object.assign(chat, {
      title: ('Conferência · ' + a.name).slice(0, 100),
      agentId: a.id,
      agentCheck: run.id,
      skills: false,
      ...(copy && { workdir: copy.dir }),
    });
    Object.assign(run, { phase: 'check', checkChatId: chat.id });
    commit();
    Promise.resolve()
      .then(() =>
        send(ctx, {
          chatId: chat.id,
          text: A.checkPrompt(a, answer, { projectName: project?.name || '', copy: !!copy }),
        })
      )
      // No check possible: the agent's ok stands, marked as not checked.
      .catch(() => finish(a.id, run.id, 'ok', answer, '', { verdict: 'ok', check: 'unsure' }));
  }
  function onCheckDone(a, chat, status, reply) {
    const run = a.runs?.find((r) => r.id === chat.agentCheck && r.status === 'running');
    if (!run) return;
    const work = store.state.chats.find((c) => c.id === run.chatId);
    const answer = [...(work?.messages || [])].reverse().find((m) => m.role === 'assistant')?.text || '';
    dropCopy(run);
    const c = status === 'done' && reply?.text ? A.checkOf(reply.text) : { result: 'unsure', note: '' };
    if (c.result !== 'failed') return finish(a.id, run.id, 'ok', answer, '', { verdict: 'ok', check: c.result });
    run.check = 'failed';
    if ((run.attempts || 1) < A.MAX_ATTEMPTS) return retry(a, run, c.note, true);
    finish(a.id, run.id, 'error', answer, 'Conferência: ' + c.note, { verdict: 'partial' });
  }
  // Every finished turn passes here; only the chats of agent runs matter.
  function onChatDone({ chatId, status }) {
    const chat = store.state.chats.find((c) => c.id === chatId);
    if (!chat?.agentId) return;
    const a = agents().find((x) => x.id === chat.agentId);
    const reply = [...chat.messages].reverse().find((m) => m.role === 'assistant');
    if (chat.agentCheck) return a && onCheckDone(a, chat, status, reply);
    const run = a?.runs?.find((r) => r.chatId === chatId && r.status === 'running');
    // A later turn in the run's chat (the person corrected or asked more): only what it learned counts.
    if (!run) {
      const before = (a?.lessons || []).length,
        had = a?.suggestion;
      if (a && status === 'done' && reply?.text)
        learn(a, reply.text, a.runs?.find((r) => r.chatId === chatId)?.id || null, 'chat');
      if (a && ((a.lessons || []).length !== before || a.suggestion !== had)) commit();
      return;
    }
    if (status === 'done' && reply?.text) {
      const o = A.outcomeOf(reply.text);
      const more = (run.attempts || 1) < A.MAX_ATTEMPTS;
      if (o.status === 'error' && o.verdict !== 'needs-you' && more) {
        learn(a, reply.text, run.id, 'run');
        return retry(a, run, o.error, false);
      }
      if (o.status === 'ok' && a.check !== false && a.criteria?.length) {
        learn(a, reply.text, run.id, 'run');
        return startCheck(a, run, reply.text);
      }
      finish(a.id, run.id, o.status, reply.text, o.error, { verdict: o.verdict });
    } else if (status === 'cancelled' || status === 'stopped')
      // Stopped by the person: not tried again by itself.
      finish(a.id, run.id, 'error', reply?.text || '', 'Você parou a execução.', { stopped: true });
    else finish(a.id, run.id, 'error', reply?.text || '', reply?.error || 'A execução foi interrompida.');
  }

  // ---- Clock -----------------------------------------------------------------------------------------------------
  // Until the AIs are probed (ctx.integrations) nothing starts: a missed time would fail as "not installed".
  const ready = () => !!deps.installed || !!ctx.integrations;
  let missed = [];
  function failStart(a, trigger, e) {
    // Could not start (AI uninstalled...): the time is recorded as an error run, the next one stays scheduled.
    const t = now();
    a.runs = [
      { id: randomUUID(), at: t, endedAt: t, trigger, status: 'error', chatId: null, summary: '', error: e.message },
      ...(a.runs || []),
    ].slice(0, A.MAX_RUNS);
    a.unseen = (a.unseen || 0) + 1;
    schedule(a);
    commit();
  }
  function tick() {
    if (!ready()) return;
    const late = missed;
    missed = [];
    for (const [a, trigger] of [
      ...late.map((a) => [a, 'catch-up']),
      ...A.dueAgents(agents(), now()).map((a) => [a, a.retryAt && a.retryAt <= now() ? 'retry' : 'schedule']),
    ])
      if (agents().includes(a) && a.enabled && !A.isRunning(a))
        try {
          start(a, trigger);
        } catch (e) {
          failStart(a, trigger, e);
        }
  }
  // At start: runs left "running" by the previous session are closed; a time missed while VeSTA was closed runs once
  // at the first tick (catch-up) or is skipped, and every other enabled agent gets its next time.
  function recover() {
    missed = [];
    for (const a of agents()) {
      for (const r of a.runs || [])
        if (r.status === 'running')
          Object.assign(r, { status: 'error', endedAt: now(), error: 'O VeSTA fechou durante a execução.' });
      if (a.enabled && a.nextRunAt && a.nextRunAt <= now() && a.catchUp && !A.installedSomewhere(a)) missed.push(a);
      else schedule(a);
    }
    if (agents().length) store.save();
    return missed.length;
  }
  const { startClock, stopClock } = clock(tick, { ms: TICK_MS, env: 'VESTA_AGENT_TICK_MS', first: recover, deps });

  return {
    keepVersion,
    create,
    update,
    toggle,
    remove,
    lesson,
    suggestion,
    criteria,
    seen,
    runNow,
    importRun,
    onChatDone,
    tick,
    recover,
    startClock,
    stopClock,
  };
}

module.exports = { createAgentEngine, TICK_MS };
