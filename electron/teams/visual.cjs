// The generated look of a team (Visual): an AI draws the desk's scenery and one sprite per agent from a request
// ("gere um visual cyberpunk"), in a hidden read-only conversation (ctx.refineAsker). The answer is one JSON that
// electron/shared/team-visual.cjs checks; a refused answer gets ONE more try with the errors. Nothing is saved until
// "Aplicar" (apply); the previous look stays whatever happens. Rules of the art: shared/team-visual.cjs.
// Visual v3 (a free scene, shared/team-scene.cjs): a ready-made style (preset, nothing copied) or a scene of the team's
// own kept in ctx.teamScenes (<userData>/team-scenes/<teamId>.html). A v1 art saved before keeps working.
// deps (tests): { now() }
const { UserError } = require('../app/errors.cjs');
const { parseJson } = require('../refine/ask.cjs');
const V = require('../shared/team-visual.cjs');
const S = require('../shared/team-scene.cjs');

const SKELETON = {
  version: 1,
  name: 'Nome do estilo',
  palette: { bg: '#0b0b14', fg: '#e8eaf6', accent: '#ff3d9a', wire: '#5a6390', wireHot: '#00e5ff', packet: '#ffe45e' },
  background:
    '<svg viewBox="0 0 1600 900" xmlns="http://www.w3.org/2000/svg"><rect width="1600" height="900" fill="#0b0b14"/></svg>',
  agents: {
    voce: {
      sprite:
        '<svg viewBox="0 0 160 160" xmlns="http://www.w3.org/2000/svg"><style>.p{animation:p 1s ease-in-out infinite alternate}@keyframes p{to{opacity:.4}}</style>' +
        '<circle cx="80" cy="80" r="40" fill="#ff3d9a"/>' +
        '<g data-state="idle"><rect x="66" y="74" width="28" height="6" fill="#fff"/></g>' +
        '<g data-state="working"><rect class="p" x="62" y="70" width="36" height="14" fill="#fff"/></g>' +
        '<g data-state="talking"><circle class="p" cx="80" cy="82" r="10" fill="#fff"/></g></svg>',
      anchor: [80, 80],
    },
  },
};

const who = (m) =>
  '- ' +
  m.id +
  ': ' +
  m.name +
  ', ' +
  m.role +
  (m.lead ? ' (líder da equipe)' : '') +
  ' [IA ' +
  m.provider +
  (m.mode === 'read' ? ', só lê' : '') +
  ']';

// The whole request for the AI: the contract, a minimal valid example, who is on the team and what the person asked.
// errors: what the first try got wrong (the retry).
function buildPrompt(team, request, errors = []) {
  const ids = [...team.members.map((m) => m.id), V.HUMAN];
  const lines = [
    'Você vai desenhar o VISUAL de uma equipe de agents numa mesa de trabalho: o cenário de fundo e um personagem para cada agent (e um para a pessoa), a partir do pedido abaixo e dos nomes e papéis.',
    'Responda SOMENTE com um JSON, sem texto antes nem depois, sem explicações. Pode estar num bloco ```json.',
    '',
    'PEDIDO DA PESSOA: ' + String(request || '').trim(),
    '',
    'EQUIPE "' + team.name + '" (objetivo: ' + String(team.goal || '').slice(0, 300) + ')',
    ...team.members.map(who),
    '- ' + V.HUMAN + ': Você, a pessoa que usa a equipe; aprova e decide',
    '',
    'CONTRATO (a resposta é este JSON):',
    '{ "version": 1, "name": "<nome do estilo>",',
    '  "palette": { "bg", "fg", "accent", "wire", "wireHot", "packet" },  // cores #rgb ou #rrggbb; wire = fio quieto, wireHot = fio com conversa, packet = a mensagem que viaja',
    '  "background": "<svg viewBox=\\"0 0 1600 900\\">…</svg>",',
    '  "agents": { "<id>": { "sprite": "<svg viewBox=\\"0 0 160 160\\">…</svg>", "anchor": [x, y] } } }',
    '- ids permitidos em "agents": ' + ids.join(', ') + '. Desenhe um sprite para cada um deles.',
    '- O fundo tem viewBox exatamente 0 0 1600 900 e é o cenário (sem personagens; eles ficam por cima). Cada sprite tem viewBox exatamente 0 0 160 160, fundo transparente.',
    '- "anchor" é onde os fios entram e saem do personagem, dentro do sprite (x e y entre 0 e 160), por exemplo o centro do corpo.',
    '- Cada sprite traz três grupos: <g data-state="idle"> (parado), <g data-state="working"> (trabalhando) e <g data-state="talking"> (falando), mais as partes comuns fora deles. O app mostra um grupo por vez.',
    '- Anime DENTRO do svg (CSS @keyframes num <style> do próprio svg, ou SMIL). Nada externo.',
    '- PROIBIDO (a arte será recusada): <script>, <foreignObject>, <image>, atributos on*, href que não seja "#id", url() que não seja url(#id), @import, data:, <![CDATA[.',
    '- Tamanhos: fundo até 80 KB, cada sprite até 24 KB, tudo junto até 300 KB. Seja econômico: formas simples, poucos detalhes repetidos.',
    '- Não escreva nomes, papéis nem textos de interface na arte: o app escreve o nome e o papel sob cada personagem.',
    '',
    'EXEMPLO MÍNIMO VÁLIDO (só a estrutura; capriche muito mais no desenho):',
    JSON.stringify(SKELETON),
  ];
  if (errors.length)
    lines.push(
      '',
      'SUA RESPOSTA ANTERIOR FOI RECUSADA. Corrija estes problemas e responda de novo só com o JSON completo:',
      ...errors.slice(0, 12).map((e) => '- ' + e)
    );
  return lines.join('\n');
}

function createTeamVisual(ctx, deps = {}) {
  const store = ctx.store;
  const now = deps.now || Date.now;
  const find = (id) => {
    const t = (store.state.teams ||= []).find((x) => x.id === id);
    if (!t) throw new UserError('Equipe não encontrada');
    return t;
  };
  const idsOf = (t) => [...t.members.map((m) => m.id), V.HUMAN];
  const generating = new Set();

  // Asks the AI and returns the candidate { prompt, provider, model, createdAt, art } (not saved).
  async function generate({ id, provider, model = '', prompt }) {
    const t = find(id);
    const request = String(prompt || '').trim();
    if (!request) throw new UserError('Escreva o pedido do visual (por exemplo: "cyberpunk")');
    if (!provider) throw new UserError('Escolha a IA que vai desenhar');
    if (generating.has(id)) throw new UserError('Já tem um visual sendo gerado para esta equipe');
    generating.add(id);
    try {
      const opts = { provider, model, projectId: t.projectId, title: 'Visual da equipe' };
      let errors = [];
      for (let attempt = 0; attempt < 2; attempt++) {
        const reply = await ctx.refineAsker.ask(opts, buildPrompt(t, request, errors));
        const data = parseJson(reply);
        const checked = data ? V.validateVisual(data, idsOf(t)) : null;
        if (checked?.ok) return { prompt: request.slice(0, 500), provider, model, createdAt: now(), art: checked.art };
        errors = checked ? checked.errors : ['a resposta não tinha um JSON válido'];
      }
      throw new UserError(
        'A IA não conseguiu gerar uma arte válida (' +
          errors.slice(0, 3).join('; ') +
          '). O visual de antes foi mantido.'
      );
    } finally {
      generating.delete(id);
    }
  }

  // Saves a candidate as the team's look (checked again: the screen is not trusted with the art).
  function apply({ id, visual }) {
    const t = find(id);
    const checked = V.validateVisual(visual?.art, idsOf(t));
    if (!checked.ok) throw new UserError('Essa arte não passou na validação: ' + checked.errors.slice(0, 3).join('; '));
    ctx.teamScenes?.remove(id);
    t.visual = {
      prompt: String(visual.prompt || '').slice(0, 500),
      provider: String(visual.provider || ''),
      model: String(visual.model || ''),
      createdAt: Number(visual.createdAt) || now(),
      art: checked.art,
      enabled: true,
    };
    store.save();
    ctx.sync?.();
  }
  // A ready-made scene (no AI): saved at once; a scene file of the team's own goes.
  function applyPreset({ id, preset }) {
    const t = find(id);
    const p = S.presetOf(preset);
    if (!p) throw new UserError('Esse estilo não existe');
    t.visual = S.normalizeSceneVisual({
      version: S.VERSION,
      kind: S.KIND,
      preset: p.id,
      name: p.name,
      createdAt: now(),
    });
    ctx.teamScenes?.remove(id);
    store.save();
    ctx.sync?.();
  }
  // A scene of the team's own (the AI's, part 2): the file is written (atomically) before the team points at it.
  function applyScene({ id, html, name, prompt = '', provider = '', model = '' }) {
    const t = find(id);
    const check = S.validateScene(html);
    if (!check.ok) throw new UserError('Essa cena não passou na verificação: ' + check.errors.slice(0, 3).join('; '));
    if (!ctx.teamScenes) throw new UserError('O armazenamento das cenas não está pronto');
    ctx.teamScenes.write(id, html);
    const rev = (S.normalizeSceneVisual(t.visual)?.rev || 0) + 1;
    t.visual = S.normalizeSceneVisual({
      version: S.VERSION,
      kind: S.KIND,
      name,
      prompt,
      provider,
      model,
      createdAt: now(),
      rev,
    });
    store.save();
    ctx.sync?.();
  }
  function toggle({ id, enabled }) {
    const t = find(id);
    if (!t.visual) throw new UserError('Esta equipe ainda não tem um visual gerado');
    t.visual.enabled = !!enabled;
    store.save();
    ctx.sync?.();
  }
  function clear({ id }) {
    const t = find(id);
    delete t.visual;
    ctx.teamScenes?.remove(id);
    store.save();
    ctx.sync?.();
  }
  return { generate, apply, applyPreset, applyScene, toggle, clear };
}

module.exports = { createTeamVisual, buildPrompt, SKELETON };
