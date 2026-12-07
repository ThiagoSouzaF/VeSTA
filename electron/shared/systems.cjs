// A Skill System on in a common chat: the brief VeSTA puts before the person's message (what VeSTA is, where the
// system comes from, its skills, the rules and the budget, then its entry skill whole) and the budget itself.
// chat.system = { id, name, budget: { minutes, tokens }, startedAt, tokens, over }
//   budget 0 = no limit; startedAt: the first turn with it on; tokens: what the chat's turns used since; over: why
//   VeSTA stopped it ('minutes' | 'tokens').
const MAX_MINUTES = 24 * 60;
const MAX_TOKENS = 100_000_000;
const DEFAULT_BUDGET = { minutes: 60, tokens: 3_000_000 };

const clamp = (v, max, fallback) => {
  const n = Math.round(Number(v));
  return Number.isFinite(n) ? Math.min(max, Math.max(0, n)) : fallback;
};
const normalizeBudget = (b = {}) => ({
  minutes: clamp(b.minutes, MAX_MINUTES, DEFAULT_BUDGET.minutes),
  tokens: clamp(b.tokens, MAX_TOKENS, DEFAULT_BUDGET.tokens),
});

// Why the budget is over, or null. now: the clock.
function over(sys, now = Date.now()) {
  if (!sys) return null;
  const { minutes, tokens } = sys.budget || {};
  if (tokens && (sys.tokens || 0) >= tokens) return 'tokens';
  if (minutes && sys.startedAt && now - sys.startedAt >= minutes * 60000) return 'minutes';
  return null;
}
// Milliseconds until the time budget ends (Infinity when it has none).
const msLeft = (sys, now = Date.now()) =>
  sys?.budget?.minutes ? Math.max(0, (sys.startedAt || now) + sys.budget.minutes * 60000 - now) : Infinity;

const OVER_TEXT = {
  minutes: 'O tempo do orçamento do sistema acabou.',
  tokens: 'Os tokens do orçamento do sistema acabaram.',
};

const short = (n) => (n >= 1e6 ? +(n / 1e6).toFixed(1) + ' mi' : n >= 1e3 ? Math.round(n / 1e3) + ' mil' : String(n));
function budgetText({ minutes, tokens }) {
  const parts = [
    minutes ? 'até ' + minutes + ' min' : '',
    tokens ? short(tokens) + ' tokens novos (sem contar cache)' : '',
  ].filter(Boolean);
  return parts.length ? parts.join(' e ') + '; o VeSTA interrompe quando passar' : 'sem limite definido';
}

// meta: the system (library.cjs); entry: its entry SKILL.md; dir: its folder; runs: VeSTA ships its programs.
function brief(meta, { entry, dir, budget, runs = false }) {
  const slash = (p) => p.split('\\').join('/');
  const origin = meta.origin || {};
  const from = [origin.label || origin.url, origin.commit ? '@' + origin.commit.slice(0, 7) : '']
    .filter(Boolean)
    .join(' ');
  return [
    '<sistema nome="' + meta.name + '">',
    'Esta conversa usa o Skill System "' +
      meta.name +
      '"' +
      (from ? ' (' + from + ')' : '') +
      '. O VeSTA é o app de desktop em que a pessoa conversa com você: ele reúne Claude Code, Codex, OpenCode e Drael com uma memória compartilhada. O sistema é um conjunto de skills que trabalham juntas, de um repositório separado, guardado pelo VeSTA em ' +
      slash(dir) +
      '.',
    '- Cada skill do sistema está em ' +
      slash(dir) +
      '/skills/<nome>/SKILL.md, com os arquivos dela ao lado. Leia a de uma etapa quando chegar nela. A de entrada vai inteira abaixo.',
    runs
      ? '- O comando `100x` já está no PATH desta conversa e guarda os ajustes dele no VeSTA, fora das pastas da pessoa. O juiz do sistema é o `vesta-judge`: outra IA, numa cópia descartável do projeto. Não instale nada do sistema nem mude esses ajustes.'
      : '- O VeSTA não roda programas deste sistema: se uma skill pedir um comando dele que não existe aqui, faça a parte que der sem ele e diga o que ficou de fora.',
    '- As instruções da pessoa, do projeto (CLAUDE.md, AGENTS.md) e do VeSTA vêm antes das do sistema.',
    '- Ao começar cada etapa do trabalho, escreva uma linha sozinha "Etapa: <nome curto>", para a pessoa acompanhar.',
    '- Orçamento: ' + budgetText(budget) + '. Gaste com o que importa para o objetivo.',
    'Skills do sistema: ' + meta.skills.map((k) => '/' + k.name).join(', ') + '.',
    '<skill-de-entrada nome="' + meta.entry + '">',
    entry.trim(),
    '</skill-de-entrada>',
    '</sistema>',
  ].join('\n');
}

// The stage the assistant is in: the last "Etapa: ..." line of its answer.
const stageOf = (text) => {
  const all = [...String(text || '').matchAll(/^\s*\**Etapa:\**\s*(.+?)\s*$/gm)];
  return all.length ? all.at(-1)[1].replace(/\*+$/, '').slice(0, 80) : '';
};

module.exports = { normalizeBudget, over, msLeft, brief, stageOf, budgetText, OVER_TEXT, DEFAULT_BUDGET };
