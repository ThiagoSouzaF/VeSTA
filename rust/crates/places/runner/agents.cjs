// Agents (Agent Mode): a named job an AI does on its own, on a schedule or when the person asks, with the memory and
// the skills of VeSTA. Pure functions, no I/O: used by the engine (main process), the tests and the screen.
//
// Agent { id, name, prompt, provider, model, projectId, mode, memory, skills, skillNames[], schedule, enabled, catchUp,
//         criteria[], check, runs[], lessons[], suggestion, criteriaSuggestion, proposal, versions[], nextRunAt, retryAt,
//         unseen, createdAt, updatedAt }
//   criteria  "Pronto quando": what the person sees when the task is done; ok only with every item checked
//   check     after an ok, a second AI (read-only, fresh chat) checks the criteria before the run counts as ok
//   criteriaSuggestion { items[], at, runId } | null: criteria the agent proposed for a task without them (a yes uses them)
//   retryAt   a run with a problem is tried again sooner (1 h, then 4 h) on scheduled agents; nextRunAt is the earlier
//   skills      the "A IA decide" catalog of the library; skillNames are the agent's own skills, sent whole every run
//   mode      'read' (Consulta) | 'ask' (Pedir permissão: each command waits for the person) | 'edit' (Acesso completo)
//   schedule  { kind: 'manual' | 'daily' | 'weekdays' | 'weekly' | 'interval', time: 'HH:MM', days: [0-6], hours }
//   catchUp   a scheduled time missed while VeSTA was closed runs once when it opens
//   unseen    runs that ended since the person last opened Agent Mode (the rail badge)
// Lesson { id, text, status: 'pending' | 'kept' | 'dropped', from: 'run' | 'chat' | 'person' | 'refine' | 'place' | 'fixed',
//   at, runId }: what the agent learned; only kept ones reach the next runs. A lesson of a run that solved a problem
//   (it took a correction, or the run before had a problem) is kept at once as 'fixed', and the person can drop it;
//   the others wait for a yes. Dropped ones stay hidden so the agent does not propose them again.
// suggestion { text, at, runId } | null: a better task the agent proposed; it replaces the prompt only on a yes.
// proposal { prompt, lessons[] | null, changes[], at, chatId, provider } | null: what a refinement chat proposed (task
//   and, if given, the new kept lessons); applied only on a yes. versions[]: what the agent was before each change of
//   its task ({ n, at, note, prompt, lessons[] }, newest first; shared/refine.cjs).
// Run { id, at, endedAt, trigger: 'schedule' | 'manual' | 'catch-up' | 'retry', status: 'running' | 'ok' | 'error',
//       verdict?, attempts?, phase?: 'check', check?: 'ok' | 'failed' | 'unsure', checkChatId?, chatId, summary, error,
//       place?, usage? }: place = where it ran with VeSTA closed (chatId null, places/engine.cjs). attempts counts the
//       turns of the correction loop (a partial or failed verdict, or a failed check, gets another turn up to MAX_ATTEMPTS).
// places { <placeId>: { slug, hash, at, task, running, outdated } }: where the agent is installed to run with VeSTA
//        closed ('pc' = this PC, else a VPS of state.places; places/engine.cjs)
// Message meant for the person (this file also runs in the renderer, so it cannot require errors.cjs).
const userError = (message) => Object.assign(new Error(message), { name: 'UserError', userSafe: true });
// The same four AIs as quests.cjs (a shared file cannot require another; a test keeps both lists equal).
const PROVIDER_IDS = ['claude', 'codex', 'opencode', 'drael'];
const MODES = ['read', 'ask', 'edit'];
const KINDS = ['manual', 'daily', 'weekdays', 'weekly', 'interval'];
const INTERVALS = [1, 2, 3, 4, 6, 8, 12];
const MAX_RUNS = 30;
const MAX_NAME = 60;
const MAX_PROMPT = 8000;
const MAX_SUMMARY = 280;
const MAX_SKILLS = 8;
const MAX_LESSON = 240;
const MAX_KEPT = 20;
const MAX_LESSONS = 40;
const MAX_ERRORS = 3;
const MAX_CRITERIA = 8;
const MAX_CRITERION = 200;
const MAX_ATTEMPTS = 3;
const DAY = ['dom', 'seg', 'ter', 'qua', 'qui', 'sex', 'sáb'];
const HOUR = 3600000;

const clean = (v, max) =>
  String(v == null ? '' : v)
    .trim()
    .slice(0, max);
// One item per line (or a list), trimmed, without bullets, each once.
function normalizeCriteria(v) {
  const items = (Array.isArray(v) ? v : String(v || '').split(/\r?\n/))
    .map((x) =>
      clean(x, MAX_CRITERION + 10)
        .replace(/^(?:[-*•]|\d+[.)])\s*/, '')
        .slice(0, MAX_CRITERION)
    )
    .filter(Boolean);
  return [...new Set(items)].slice(0, MAX_CRITERIA);
}
const validTime = (t) => /^([01]\d|2[0-3]):[0-5]\d$/.test(String(t || ''));

function normalizeSchedule(s = {}) {
  const kind = KINDS.includes(s.kind) ? s.kind : 'manual';
  const time = validTime(s.time) ? s.time : '08:30';
  const days = [...new Set((Array.isArray(s.days) ? s.days : []).map(Number))]
    .filter((d) => Number.isInteger(d) && d >= 0 && d <= 6)
    .sort();
  const hours = INTERVALS.includes(Number(s.hours)) ? Number(s.hours) : 4;
  if (kind === 'weekly' && !days.length) throw userError('Escolha ao menos um dia da semana');
  return { kind, time, days: kind === 'weekly' ? days : [], hours };
}

// The next time a schedule fires strictly after `from` (local time), or null when it only runs on request.
function nextRun(schedule, from) {
  const s = normalizeSchedule(schedule);
  if (s.kind === 'manual') return null;
  if (s.kind === 'interval') return from + s.hours * HOUR;
  const [h, m] = s.time.split(':').map(Number);
  const ok = (d) => s.kind === 'daily' || (s.kind === 'weekdays' ? d >= 1 && d <= 5 : s.days.includes(d));
  const t = new Date(from);
  t.setHours(h, m, 0, 0);
  for (let i = 0; i < 8; i++) {
    if (t.getTime() > from && ok(t.getDay())) return t.getTime();
    t.setDate(t.getDate() + 1);
    t.setHours(h, m, 0, 0); // a DST change never shifts the hour
  }
  return null;
}

// How the schedule reads on the screen.
function describeSchedule(schedule) {
  const s = normalizeSchedule(schedule);
  if (s.kind === 'manual') return 'Só quando você pedir';
  if (s.kind === 'interval') return s.hours === 1 ? 'A cada hora' : 'A cada ' + s.hours + ' horas';
  const at = ' às ' + s.time;
  if (s.kind === 'daily') return 'Todo dia' + at;
  if (s.kind === 'weekdays') return 'Dias úteis' + at;
  const names = s.days.map((d) => DAY[d]);
  if (names.length === 7) return 'Todo dia' + at;
  const list = names.length > 1 ? names.slice(0, -1).join(', ') + ' e ' + names[names.length - 1] : names[0];
  return list.charAt(0).toUpperCase() + list.slice(1) + at;
}

// What the person typed, checked; `prev` keeps what is not part of the form (runs, ids, dates).
function normalizeAgent(input = {}, prev = null) {
  const name = clean(input.name, MAX_NAME);
  if (!name) throw userError('Dê um nome ao agent');
  const prompt = clean(input.prompt, MAX_PROMPT);
  if (!prompt) throw userError('Escreva o que o agent deve fazer');
  if (!PROVIDER_IDS.includes(input.provider)) throw userError('Escolha a IA do agent');
  return {
    ...(prev || {}),
    name,
    prompt,
    provider: input.provider,
    model: clean(input.model, 120),
    projectId: input.projectId || null,
    mode: MODES.includes(input.mode) ? input.mode : 'read',
    memory: input.memory !== false,
    skills: input.skills !== false,
    skillNames: [...new Set((Array.isArray(input.skillNames) ? input.skillNames : []).map((n) => clean(n, 80)))]
      .filter(Boolean)
      .slice(0, MAX_SKILLS),
    schedule: normalizeSchedule(input.schedule),
    enabled: input.enabled !== false,
    catchUp: input.catchUp !== false,
    criteria: normalizeCriteria(input.criteria),
    check: input.check !== false,
  };
}

const isRunning = (a) => (a.runs || []).some((r) => r.status === 'running');
const lastRun = (a) => (a.runs || [])[0] || null;
// Installed in a place (places/engine.cjs: { pc | <vps id>: { slug, hash, at, running, outdated } }): the place runs it.
const installedSomewhere = (a) => !!a.places && Object.keys(a.places).length > 0;
// Enabled agents whose time has come; one already running waits for its next time; one installed in a place runs
// there, never twice.
const dueAgents = (agents, now) =>
  (agents || []).filter(
    (a) => a.enabled && a.nextRunAt && a.nextRunAt <= now && !isRunning(a) && !installedSomewhere(a)
  );

// The agent's last words as a one-line result: its "Resumo:" line when it wrote one, else the start of the answer.
function summaryOf(text) {
  const src = String(text || '').replace(/```[\s\S]*?```/g, ' ');
  const tagged = /(?:^|\n)\s*(?:\*\*)?Resumo:?(?:\*\*)?:?\s*(.+)/i.exec(src);
  const plain = (tagged ? tagged[1] : src)
    .replace(/[#>*_`|[\]]/g, '')
    .replace(/\s+/g, ' ')
    .trim();
  return plain.length > MAX_SUMMARY ? plain.slice(0, MAX_SUMMARY - 1).trimEnd() + '…' : plain;
}

// Tagged lines at the end of a reply (also bold or in a list): "Lição: ..." (up to 2) and "Pedido sugerido: ...".
const LESSON = /^\s*(?:[-*]\s*)?(?:\*\*)?Li[çc][ãa]o:?(?:\*\*)?:?\s*(.+)$/gim;
const SUGGESTION = /^\s*(?:[-*]\s*)?(?:\*\*)?Pedido sugerido:?(?:\*\*)?:?\s*(.+)$/im;
const noCode = (text) => String(text || '').replace(/```[\s\S]*?```/g, ' ');
const plainLine = (t, max) => {
  const v = String(t).replace(/[*_`]/g, '').replace(/\s+/g, ' ').trim();
  return v.length > max ? v.slice(0, max - 1).trimEnd() + '…' : v;
};
// "Veredito: ok | parcial | falhou | precisa de você". Only ok is a success; an answer without a verdict (older runs)
// keeps the old rule: the answer came, so ok.
const VERDICT = /^\s*(?:[-*]\s*)?(?:\*\*)?Veredito:?(?:\*\*)?:?\s*(.+)$/im;
const VERDICT_LABEL = { partial: 'Parcial', failed: 'Falhou', 'needs-you': 'Precisa de você' };
function verdictOf(text) {
  const m = VERDICT.exec(noCode(text));
  const w = m ? m[1].replace(/[*_`]/g, '').trim().toLowerCase() : '';
  if (/^(ok|aprovad|tudo certo)/.test(w)) return 'ok';
  if (/^parcial/.test(w)) return 'partial';
  if (/^(falh|erro)/.test(w)) return 'failed';
  if (/^precisa/.test(w)) return 'needs-you';
  return null;
}
// How a finished answer counts: { status: 'ok' | 'error', verdict, error }.
function outcomeOf(text) {
  const verdict = verdictOf(text);
  if (!verdict || verdict === 'ok') return { status: 'ok', verdict, error: '' };
  return { status: 'error', verdict, error: VERDICT_LABEL[verdict] + ': ' + summaryOf(text) };
}
// "Critério sugerido: …" lines (up to 5), proposed by a run of a task without criteria.
const CRITERION = /^\s*(?:[-*]\s*)?(?:\*\*)?Crit[ée]rio sugerido:?(?:\*\*)?:?\s*(.+)$/gim;
const criteriaOf = (text) =>
  normalizeCriteria(
    [...noCode(text).matchAll(CRITERION)].map((m) => plainLine(m[1], MAX_CRITERION)).filter((t) => t.length > 3)
  ).slice(0, 5);

// The independent check ends with "Conferência: ok", "Conferência: falhou: …" or "Conferência: não deu: …".
const CHECK = /^\s*(?:[-*]\s*)?(?:\*\*)?Confer[êe]ncia:?(?:\*\*)?:?\s*(.+)$/im;
function checkOf(text) {
  const m = CHECK.exec(noCode(text));
  const w = m ? plainLine(m[1], 400) : '';
  const note = w.replace(/^[^:—-]+[:—-]\s*/, '').trim();
  if (/^ok/i.test(w)) return { result: 'ok', note: '' };
  if (/^falh/i.test(w)) return { result: 'failed', note: note || summaryOf(text) };
  return { result: 'unsure', note: note || summaryOf(text) };
}
// The check uses a lighter model when the agent runs on the heaviest Claude ones; the other AIs keep theirs.
const checkModel = (a) =>
  a.provider === 'claude' && (!a.model || /opus|fable/i.test(a.model)) ? 'claude-sonnet-5-5' : a.model || '';

// The next turn of the correction loop, in the same chat (VeSTA) or after the last answer (the runner, see
// followUpPrompt). reason: what is missing, from the verdict or from the check.
function retryPrompt({ reason, attempt, check = false }) {
  return [
    (check
      ? 'Uma conferência independente, feita por outra IA, não aprovou o resultado: '
      : 'Seu veredito não foi ok: ') +
      String(reason || 'sem detalhe').replace(/[.\s]+$/, '') +
      '.',
    'Esta é a tentativa ' +
      attempt +
      ' de ' +
      MAX_ATTEMPTS +
      ' desta execução. Corrija o que faltou, por outro caminho se o anterior não deu, e confira de novo o resultado como a pessoa vai vê-lo.',
    'Termine de novo com "Resumo: …" e "Veredito: …". Se o que destravou valer para as próximas vezes, escreva também "Lição: …". Se não depende de você, use "Veredito: precisa de você" e diga exatamente o que a pessoa deve fazer.',
  ].join('\n');
}
// The runner has no chat: the next call gets the first prompt again, the last answer and the retry.
const followUpPrompt = (base, last, retry) =>
  base + '\n\n## Sua resposta na tentativa anterior\n' + String(last || '').slice(-4000) + '\n\n## Agora\n' + retry;

// The message of the independent check: the task, the criteria and what the agent says it did. copy: it runs in a
// disposable copy of the project with full access (util/judge-copy.cjs); otherwise it only reads.
function checkPrompt(agent, answer, { projectName = '', copy = false } = {}) {
  return [
    'Você confere o trabalho do agent "' +
      agent.name +
      '" do VeSTA' +
      (projectName ? ', no projeto ' + projectName : '') +
      '. Ele diz que terminou. Não confie no relato: confira você mesmo.' +
      (copy
        ? ' Você está numa cópia descartável do projeto, com acesso total: rode, instale, suba o app e abra o que a pessoa abriria. Nada do que mudar aqui volta para a pessoa, então não conserte o trabalho: só confira.'
        : ' Sem alterar nada: leia arquivos, rode só comandos que não mudam nada, abra o que a pessoa abriria.'),
    '## Tarefa do agent\n' + agent.prompt,
    '## Pronto quando\n' + agent.criteria.map((c) => '- ' + c).join('\n'),
    '## O que o agent respondeu\n' + String(answer || '').slice(-4000),
    '## Como responder\nPara cada item de "Pronto quando", diga em uma linha se passou e como conferiu. Termine com uma destas linhas:\n' +
      '- "Conferência: ok", só se todos passaram.\n' +
      '- "Conferência: falhou: <o que não passou, em uma frase>".\n' +
      '- "Conferência: não deu: <por quê>", quando não foi possível conferir (sem acesso, sem a ferramenta).',
  ].join('\n\n');
}

// When a run with a problem is tried again: 1 h after it, then 4 h after the retry; never for an agent that only
// runs on request, one that waits for the person, one installed in a place, a run the person stopped, nor after a
// start that never happened.
const RETRY_DELAYS = [HOUR, 4 * HOUR];
function retryAt(agent) {
  if (!agent.enabled || normalizeSchedule(agent.schedule).kind === 'manual' || installedSomewhere(agent)) return null;
  const runs = agent.runs || [];
  const last = runs[0];
  if (!last || last.status !== 'error' || last.verdict === 'needs-you' || last.stopped) return null;
  if (!last.chatId || !last.endedAt) return null;
  let n = 0;
  while (runs[n]?.trigger === 'retry') n++;
  return n < RETRY_DELAYS.length ? last.endedAt + RETRY_DELAYS[n] : null;
}
// A run solved a problem when it took more than one turn, or when the run before it had a problem: then what it
// learned counts at once.
const solvedProblem = (run, previous) =>
  (run.attempts || 1) > 1 || run.check === 'failed' || previous?.status === 'error';

function lessonsOf(text) {
  return [...noCode(text).matchAll(LESSON)]
    .map((m) => plainLine(m[1], MAX_LESSON))
    .filter((t) => t.replace(/[.…\s]/g, '').length > 3) // not the "Lição: …" of the instructions
    .slice(0, 2);
}
function suggestionOf(text) {
  const m = SUGGESTION.exec(noCode(text));
  return m ? clean(m[1], MAX_PROMPT) : '';
}
// A lesson the agent already has (same words, ignoring case and spaces) is not added again.
const sameLesson = (a, b) => plainLine(a, MAX_LESSON).toLowerCase() === plainLine(b, MAX_LESSON).toLowerCase();
const keptLessons = (a) => (a.lessons || []).filter((l) => l.status === 'kept');
const pendingLessons = (a) => (a.lessons || []).filter((l) => l.status === 'pending');
// The failures since the last run that worked, newest first: the next run is told so it does not repeat them.
function recentErrors(agent) {
  const out = [];
  for (const r of agent.runs || []) {
    if (r.status === 'ok') break;
    if (r.status === 'error') out.push(r);
  }
  return out.slice(0, MAX_ERRORS);
}

// The message a run sends: who the agent is, the rules of working alone, what it learned, its recent failures, its
// last result, its own skills, then the task. skills: [{ name, body }] (read by the engine from the library).
// standalone: the run happens in an agents folder with VeSTA closed (runner/vesta-agent.cjs), without memory nor library.
function buildPrompt(agent, { now = Date.now(), projectName = '', skills = [], standalone = false } = {}) {
  const last = (agent.runs || []).find((r) => r.status === 'ok' && r.summary);
  const when = new Date(now).toLocaleString('pt-BR', { dateStyle: 'full', timeStyle: 'short' });
  const day = (t) => new Date(t).toLocaleString('pt-BR', { dateStyle: 'short', timeStyle: 'short' });
  const kept = keptLessons(agent).slice(0, MAX_KEPT);
  const errors = recentErrors(agent);
  return [
    'Você é o agent "' + agent.name + '" do VeSTA, rodando sozinho (' + when + '): ninguém está acompanhando agora.',
    '## Como trabalhar\n' +
      (standalone
        ? '- Você roda pelo agendador deste computador, com o VeSTA fechado: sem a memória do VeSTA. Trabalhe com a pasta' +
          (projectName ? ' do projeto ' + projectName : '') +
          ' e com as skills abaixo.\n'
        : '- Use a memória ' +
          (projectName ? 'do projeto ' + projectName : 'do VeSTA') +
          (agent.skills ? ' e as skills disponíveis' : '') +
          ' quando ajudarem.\n') +
      '- Não publique nada fora deste computador (push, PR, comentários, mensagens, e-mails): prepare e descreva para a pessoa aprovar.\n' +
      '- Se travar ou precisar de uma decisão, pare e diga exatamente o que precisa.\n' +
      '- Termine com uma linha "Resumo: …" de uma frase: o que fez, o que achou ou o que precisa da pessoa.\n' +
      '- Depois, uma linha "Veredito: ok", "Veredito: parcial", "Veredito: falhou" ou "Veredito: precisa de você". ok só quando tudo o que a tarefa pede funciona de fato e você conferiu o resultado como a pessoa vai vê-lo; o que você não conseguiu conferir torna o veredito parcial. Testes passando não bastam se o resultado em si tem problema.\n' +
      '- Se aprendeu algo que deve valer nas próximas vezes (um atalho, uma armadilha, uma preferência da pessoa), escreva também uma linha "Lição: …" por aprendizado, no máximo duas. Se a pessoa corrigir você nesta conversa, faça o mesmo. A lição de um problema que você resolveu vale já; as outras a pessoa aprova antes.\n' +
      (agent.criteria?.length
        ? ''
        : '- Esta tarefa ainda não diz quando está pronta. Proponha de 2 a 5 critérios, cada um numa linha "Critério sugerido: …": o que a pessoa vê quando dá certo, algo que dá para conferir. Valem com o sim dela.\n') +
      '- Se a tarefa abaixo estiver ambígua ou desatualizada, proponha uma versão melhor numa linha "Pedido sugerido: …". Ela só vale com o sim da pessoa.',
    agent.criteria?.length
      ? '## Pronto quando\n' +
        agent.criteria.map((c) => '- ' + c).join('\n') +
        '\nConfira cada item como a pessoa vai ver e diga, item por item, se passou. Veredito ok só com todos passando.' +
        (agent.check !== false ? ' Depois de você, outra IA confere estes itens.' : '')
      : '',
    kept.length ? '## O que você já aprendeu\n' + kept.map((l) => '- ' + l.text).join('\n') : '',
    errors.length
      ? '## Execuções com problema desde a última que deu certo\n' +
        errors.map((r) => '- ' + day(r.at) + ': ' + (r.error || r.summary || 'sem detalhe')).join('\n') +
        '\nResolva o que ficou pendente antes de dar ok e não repita o mesmo caminho. Se o problema não depende de você, diga exatamente o que a pessoa precisa fazer.'
      : '',
    last ? '## Última execução que deu certo\n' + last.summary : '',
    skills.length
      ? '## Skills deste agent\nSiga estas skills, escolhidas pela pessoa para este trabalho.\n\n' +
        skills.map((k) => '<skill nome="' + k.name + '">\n' + k.body + '\n</skill>').join('\n\n')
      : '',
    '## Tarefa\n' + agent.prompt,
  ]
    .filter(Boolean)
    .join('\n\n');
}

module.exports = {
  PROVIDER_IDS,
  MODES,
  KINDS,
  INTERVALS,
  MAX_RUNS,
  DAY,
  normalizeSchedule,
  nextRun,
  describeSchedule,
  normalizeAgent,
  isRunning,
  installedSomewhere,
  lastRun,
  dueAgents,
  summaryOf,
  lessonsOf,
  verdictOf,
  outcomeOf,
  VERDICT_LABEL,
  MAX_ATTEMPTS,
  normalizeCriteria,
  criteriaOf,
  checkOf,
  checkModel,
  retryPrompt,
  followUpPrompt,
  checkPrompt,
  retryAt,
  solvedProblem,
  suggestionOf,
  sameLesson,
  keptLessons,
  pendingLessons,
  recentErrors,
  buildPrompt,
  MAX_LESSONS,
};
