// The review of a generated scene (teams/scene-gen.cjs), pure part: what is wrong with the layout the scene reported,
// how much of a picture moved, whether a round passes, and the texts the AI gets (the first request and the review of
// each round, with the measures of the offscreen renderer, teams/scene-render.cjs).
const S = require('../shared/team-scene.cjs');

// The tag VeSTA puts under each seat (README, "Visual das equipes"): about this size in the 1600 x 900 space.
const TAG_W = 170;
const TAG_H = 36;
const STATE_NAMES = { idle: 'parado', working: 'trabalhando', talking: 'falando', waiting: 'esperando' };

// What the scene's `ready` lacks, as blocking problems (empty when readSceneMessage accepts it).
function readyProblems(raw, ids) {
  if (!raw || typeof raw !== 'object') return ['a cena não mandou `ready`'];
  const out = [];
  const inRange = (x, y) =>
    Number.isFinite(x) && Number.isFinite(y) && x >= 0 && y >= 0 && x <= S.STAGE_W && y <= S.STAGE_H;
  for (const id of ids) {
    const s = raw.seats?.[id];
    const a = raw.anchors?.[id];
    if (!s) out.push('falta o seat de "' + id + '"');
    else if (!inRange(s.x, s.y)) out.push('o seat de "' + id + '" está fora de 1600 x 900 ou não é {x, y}');
    if (!a) out.push('falta o anchor de "' + id + '"');
    else if (!Array.isArray(a) || !inRange(a[0], a[1]))
      out.push('o anchor de "' + id + '" está fora de 1600 x 900 ou não é [x, y]');
  }
  if (!out.length && !S.readSceneMessage(raw, ids)) out.push('o `ready` não segue o protocolo (veja PROTOCOLO.md)');
  return out;
}

const tagBox = (s) => ({ x0: s.x - TAG_W / 2, x1: s.x + TAG_W / 2, y0: s.y, y1: s.y + TAG_H });
const hits = (a, b) => a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1;
// Warnings about the layout (not blocking): tags over each other, out of the stage, over a face (likely: the face is
// above the anchor, which the guide asks to be the chest), a seat above its own character.
function layoutWarnings({ seats, anchors }, cast) {
  const out = [];
  const name = (id) => cast.find((m) => m.id === id)?.name || id;
  const ids = cast.map((m) => m.id).filter((id) => seats[id] && anchors[id]);
  for (let i = 0; i < ids.length; i++) {
    const a = ids[i],
      box = tagBox(seats[a]);
    if (box.x0 < 0 || box.x1 > S.STAGE_W || box.y1 > S.STAGE_H)
      out.push('a etiqueta de ' + name(a) + ' sai da mesa (seat perto demais da borda)');
    if (seats[a].y < anchors[a][1] - 20)
      out.push('o seat de ' + name(a) + ' está acima do anchor: a etiqueta deve ficar logo abaixo do personagem');
    for (let j = i + 1; j < ids.length; j++)
      if (hits(box, tagBox(seats[ids[j]])))
        out.push('as etiquetas de ' + name(a) + ' e ' + name(ids[j]) + ' se sobrepõem');
    for (const b of ids) {
      const [ax, ay] = anchors[b];
      const face = { x0: ax - 45, x1: ax + 45, y0: ay - 150, y1: ay - 25 };
      if (hits(box, face))
        out.push('a etiqueta de ' + name(a) + ' provavelmente cobre o rosto de ' + (a === b ? 'si mesmo' : name(b)));
    }
  }
  const near = (p, q) => Math.hypot(p[0] - q[0], p[1] - q[1]) < 60;
  for (let i = 0; i < ids.length; i++)
    for (let j = i + 1; j < ids.length; j++)
      if (near(anchors[ids[i]], anchors[ids[j]]))
        out.push('os anchors de ' + name(ids[i]) + ' e ' + name(ids[j]) + ' estão quase no mesmo lugar');
  return out;
}

// Share (0..100) of pixels that changed between two pictures of the same size (BGRA or RGBA, 4 bytes per pixel).
function changedPct(a, b) {
  if (!a || !b || a.length !== b.length || !a.length) return 0;
  let n = 0;
  for (let i = 0; i < a.length; i += 4)
    if (Math.abs(a[i] - b[i]) + Math.abs(a[i + 1] - b[i + 1]) + Math.abs(a[i + 2] - b[i + 2]) > 30) n++;
  return Math.round((n / (a.length / 4)) * 10000) / 100;
}

// A round passes when the document is valid, the scene said ready in time with every seat and anchor, and nothing
// failed (console errors, network, navigation).
const passes = (r) => !!r && r.valid !== false && !!r.ready && !r.errors?.length && !r.problems?.length;

const num = (n) => String(n).replace('.', ',');
const pct = (n) => num(n) + '%';
// Below this the review asks to make the scene lighter (measured drawing the canvas on the CPU: teams/scene-render.cjs).
const MIN_FPS = 50;
// A state whose picture changes less than this in 0.45 s looks frozen.
const MIN_MOTION = 1;
const BIG_BYTES = 400 * 1024;

// What the AI must fix after a round, as concrete items (first what keeps the round from passing, then the rest).
function fixList(r) {
  const out = [];
  for (const e of r.problems || []) out.push('Resolva: ' + e + '.');
  for (const e of r.errors || []) out.push('Elimine o erro: ' + e + '.');
  if (r.fps != null && r.fps < MIN_FPS)
    out.push(
      'A cena roda a ' +
        r.fps +
        ' quadros/s com o canvas desenhado na CPU (mínimo ' +
        MIN_FPS +
        ', alvo 60' +
        (r.worstFrameMs ? '; pior intervalo ' + r.worstFrameMs + ' ms' : '') +
        '). Deixe-a mais leve: pinte o cenário estático UMA vez num canvas fora da tela e copie com drawImage a cada quadro; tire shadowBlur, filter (blur) e gradientes recriados por quadro; menos partículas e formas por quadro; um único requestAnimationFrame.'
    );
  for (const [st, v] of Object.entries(r.motion || {}))
    if (v < MIN_MOTION)
      out.push(
        'O estado "' +
          (STATE_NAMES[st] || st) +
          '" quase não se mexe (' +
          pct(v) +
          ' dos pixels mudam em 0,45 s). Dê acting contínuo a cada personagem nesse estado (respiração, gesto, objeto em uso) e vida ao cenário.'
      );
  for (const [st, who] of Object.entries(r.still || {}))
    if (who.length)
      out.push(
        'Sem movimento visível em "' +
          (STATE_NAMES[st] || st) +
          '": ' +
          who.join(', ') +
          '. Anime esses personagens nesse estado (as folhas de close mostram os dois instantes iguais).'
      );
  for (const w of r.warnings || []) {
    if (/cobre o rosto/.test(w))
      out.push('Corrija: ' + w + '. Mova o seat (a etiqueta fica logo abaixo do personagem, nunca sobre um rosto).');
    else if (/sai da mesa/.test(w))
      out.push('Corrija: ' + w + '. Traga o seat para dentro (a etiqueta tem ~170 x 36).');
    else if (/se sobrepõem/.test(w)) out.push('Corrija: ' + w + '. Afaste os seats ou os personagens.');
    else out.push('Corrija: ' + w + '.');
  }
  if (r.bytes > BIG_BYTES)
    out.push('O documento tem ' + Math.round(r.bytes / 1024) + ' KB: enxugue para menos de 400 KB.');
  return out;
}
// The measures of a render, as lines of text.
function measureLines(r) {
  const out = [];
  out.push(
    r.ready
      ? 'ready em ' + r.readyMs + ' ms (limite ' + S.READY_TIMEOUT_MS + ' ms)'
      : 'SEM ready (a cena não respondeu)'
  );
  if (r.fps != null)
    out.push(
      'quadros por segundo da cena (canvas desenhado na CPU, sem GPU): ' +
        r.fps +
        ' (alvo 60, mínimo ' +
        MIN_FPS +
        ')' +
        (r.busyMs != null
          ? '; o JavaScript da cena leva ' +
            num(r.busyMs) +
            ' ms por quadro (95% até ' +
            num(r.busyP95) +
            ' ms; o resto é pintura)'
          : '') +
        (r.worstFrameMs != null ? '; pior intervalo ' + r.worstFrameMs + ' ms' : '')
    );
  if (r.motion && Object.keys(r.motion).length)
    out.push(
      'pixels que mudam em 0,45 s: ' +
        Object.entries(r.motion)
          .map(([s, v]) => (STATE_NAMES[s] || s) + ' ' + pct(v))
          .join(' · ')
    );
  for (const [s, who] of Object.entries(r.still || {}))
    if (who.length) out.push('sem movimento visível em "' + (STATE_NAMES[s] || s) + '": ' + who.join(', '));
  if (r.bytes) out.push('tamanho do documento: ' + Math.round(r.bytes / 1024) + ' KB (máximo 1536 KB, mire < 400 KB)');
  for (const e of r.problems || []) out.push('PROBLEMA: ' + e);
  for (const e of r.errors || []) out.push('ERRO: ' + e);
  for (const w of r.warnings || []) out.push('aviso: ' + w);
  if (!r.errors?.length && !r.problems?.length) out.push('sem erros');
  return out;
}

const castLine = (m) => '- ' + m.id + ': ' + m.name + ', ' + m.role + (m.lead ? ' (líder)' : '');
// The first turn: what the person asked, the team, where to work and the guide (whole: it is what makes the quality).
function firstText({ request, cast, base, rounds, guide }) {
  return [
    'Você vai criar a CENA ANIMADA da mesa de uma equipe no VeSTA: um documento HTML autocontido que desenha e anima a sala e um personagem para cada membro, seguindo o guia abaixo.',
    '',
    'PEDIDO DA PESSOA: ' + String(request || '').trim(),
    '',
    base
      ? 'PONTO DE PARTIDA: scene.html já tem o estilo pronto "' +
        base +
        '" (funciona e segue o protocolo). Transforme-o no que a pessoa pediu: pode reescrever o quanto precisar, mantendo o protocolo e o elenco dinâmico.'
      : 'PONTO DE PARTIDA: scene.html tem só um esqueleto mínimo que segue o protocolo. Desenhe tudo.',
    '',
    'A EQUIPE (a cena recebe isto no `init`, mas precisa funcionar com qualquer equipe de 1 a 6 agents + voce):',
    ...cast.map(castLine),
    '',
    'COMO TRABALHAR:',
    '- Edite SOMENTE o arquivo scene.html desta pasta (é o único que você pode alterar; qualquer outro arquivo é negado e apagado). Não rode comandos e não use a internet: estão bloqueados.',
    '- Depois de cada resposta sua, o VeSTA roda a cena isolada, tira capturas e mede (ready, fps, movimento, erros, etiquetas). Na próxima mensagem você recebe as capturas e as medidas para criticar e corrigir. Serão ' +
      rounds +
      ' rodada(s) no total; vale a última que passar sem erros.',
    '- Ao terminar cada rodada, responda só com um resumo curto do que fez (o arquivo é o que conta).',
    '- Coloque em <title> um nome curto para o estilo (até 30 letras).',
    '',
    'GUIA:',
    guide,
  ].join('\n');
}

// The review turn after round `round` (1-based) of `rounds`; `vision`: the AI receives the captures as images;
// `changed`: whether scene.html changed in that round (a review round that changed nothing is called out).
function reviewText({ round, rounds, result, vision, shots = [], valid = true, validErrors = [], changed = true }) {
  const last = round + 1 === rounds;
  const ok = passes(result);
  const fixes = fixList(result);
  const lines = [
    'RODADA ' + round + ' de ' + rounds + ' CONFERIDA PELO VESTA. ' + (ok ? 'A cena PASSOU.' : 'A cena NÃO PASSOU.'),
  ];
  if (!changed)
    lines.push(
      'ATENÇÃO: você NÃO alterou scene.html nessa rodada; ela foi desperdiçada. Desta vez edite o arquivo de verdade.'
    );
  if (!valid) lines.push('O documento foi recusado: ' + validErrors.join('; '));
  lines.push('', 'MEDIDAS:', ...measureLines(result).map((l) => '- ' + l));
  if (shots.length)
    lines.push(
      '',
      vision ? 'CAPTURAS ANEXADAS (abra e olhe cada uma):' : 'Esta IA não recebe imagens: use só as medidas acima.',
      ...shots.map((s) => '- ' + s.name + ': ' + s.label)
    );
  lines.push('');
  if (fixes.length)
    lines.push(
      'CORREÇÕES OBRIGATÓRIAS NESTA RODADA (faça todas, em scene.html):',
      ...fixes.map((f, i) => i + 1 + '. ' + f),
      ''
    );
  lines.push(
    'AGORA: ' +
      (fixes.length ? 'faça as correções acima e, depois, ' : '') +
      'critique como diretor(a) de arte e de animação exigente, com base no pedido, no guia e nas capturas, e melhore pelo menos ' +
      (fixes.length ? 'mais uma coisa' : 'três coisas concretas') +
      ' que se vê nas capturas (personagens rígidos, estados sem acting, sala vazia ou poluída, rostos ilegíveis, pouca vida no cenário, mensagem sem reação). Edite scene.html: uma rodada sem mudança no arquivo não vale nada.' +
      (last
        ? ' Esta é a última rodada. Pode mudar sem medo: se ela quebrar a cena, o VeSTA fica com a última rodada que passou.'
        : '') +
      ' Responda com um resumo curto do que mudou.'
  );
  return lines.join('\n');
}

// When a review round changed nothing although there was something to fix: the same turn is asked again, directly.
function insistText(fixes) {
  return [
    'Você respondeu sem alterar scene.html. Isso não serve: a rodada só conta com o arquivo editado.',
    fixes.length
      ? 'Faça AGORA, editando scene.html, estas correções:'
      : 'Faça AGORA pelo menos três melhorias concretas que se veem nas capturas, editando scene.html.',
    ...fixes.map((f, i) => i + 1 + '. ' + f),
    'Use a ferramenta de edição no arquivo scene.html desta pasta e depois responda com um resumo curto do que mudou.',
  ].join('\n');
}

module.exports = {
  TAG_W,
  TAG_H,
  STATE_NAMES,
  readyProblems,
  layoutWarnings,
  changedPct,
  passes,
  measureLines,
  fixList,
  firstText,
  reviewText,
  insistText,
  MIN_FPS,
  MIN_MOTION,
};
