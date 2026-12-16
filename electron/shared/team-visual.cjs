// The generated look of a team (pure, shared with the renderer): what the AI must answer and the structural check of it.
// The art is never injected into the page: the screen draws each piece as an <img> with a data: URL (an SVG image
// runs no script and loads nothing). This check is the first of two filters; the renderer sanitizes again.
const HUMAN = 'voce';
const VERSION = 1;
const STATES = ['idle', 'working', 'talking'];
const PALETTE_KEYS = ['bg', 'fg', 'accent', 'wire', 'wireHot', 'packet'];
const BG_VIEWBOX = [1600, 900];
const SPRITE_BOX = 160;
const LIMITS = { background: 80 * 1024, sprite: 24 * 1024, total: 300 * 1024, name: 40 };

// Tokens that never belong in a drawing for the desk (matched on the lowercase text).
const DANGEROUS = [
  [/<\s*script/, 'script'],
  [/<\s*foreignobject/, 'foreignObject'],
  [/<\s*(iframe|embed|object|image|audio|video|canvas|link|meta)\b/, 'elemento externo (image, iframe, embed...)'],
  [/<!\s*(entity|doctype)/, 'DOCTYPE ou ENTITY'],
  [/<\?/, 'instrução de processamento'],
  [/[\s"'/]on[a-z]+\s*=/, 'handler on*'],
  [/javascript\s*:|vbscript\s*:/, 'javascript:'],
  [/@import/, '@import'],
  [/data\s*:/, 'data:'],
  [/expression\s*\(|-moz-binding|behavior\s*:/, 'CSS ativo'],
  [/attributename\s*=\s*["']?\s*(xlink:)?href/, 'animação de href'],
];
// href only to "#id"; url() only to "#id".
const BAD_HREF = /(?:xlink:)?href\s*=\s*(?:"(?!#)[^"]*"|'(?!#)[^']*'|(?!["'#])[^\s>]+)/;
const BAD_URL = /url\s*\(\s*(?!["']?\s*#)/;

const HEX = /^#(?:[0-9a-f]{3}|[0-9a-f]{6})$/i;
const bytes = (s) => (typeof TextEncoder === 'function' ? new TextEncoder().encode(s).length : s.length);

function svgProblems(svg, label, [w, h], maxBytes) {
  const out = [];
  if (typeof svg !== 'string' || !/^\s*<svg[\s>]/i.test(svg)) return [label + ': precisa começar com <svg>'];
  if (bytes(svg) > maxBytes) out.push(label + ': grande demais (máximo ' + Math.round(maxBytes / 1024) + ' KB)');
  const box = /<svg[^>]*\sviewBox\s*=\s*["']\s*([-\d.]+)[\s,]+([-\d.]+)[\s,]+([-\d.]+)[\s,]+([-\d.]+)\s*["']/i.exec(
    svg
  );
  if (!box || Number(box[1]) !== 0 || Number(box[2]) !== 0 || Number(box[3]) !== w || Number(box[4]) !== h)
    out.push(label + ': o viewBox precisa ser "0 0 ' + w + ' ' + h + '"');
  const low = svg.toLowerCase();
  for (const [re, name] of DANGEROUS) if (re.test(low)) out.push(label + ': não pode ter ' + name);
  if (BAD_HREF.test(low)) out.push(label + ': href só pode apontar para "#id"');
  if (BAD_URL.test(low)) out.push(label + ': url() só pode apontar para "#id"');
  return out;
}

// raw: the AI's answer already parsed (object) or a JSON text. memberIds: the ids that exist (members + 'voce').
// Returns { ok, art, errors[] }; art is the clean copy (only the contract's fields), null when it failed.
function validateVisual(raw, memberIds = []) {
  let data = raw;
  if (typeof raw === 'string') {
    try {
      data = JSON.parse(raw);
    } catch {
      return { ok: false, art: null, errors: ['a resposta não é um JSON válido'] };
    }
  }
  if (!data || typeof data !== 'object' || Array.isArray(data))
    return { ok: false, art: null, errors: ['a resposta precisa ser um objeto JSON'] };
  const errors = [];
  if (data.version !== VERSION) errors.push('version precisa ser ' + VERSION);
  const name = String(data.name ?? '')
    .replace(/\s+/g, ' ')
    .trim()
    .slice(0, LIMITS.name);
  if (!name) errors.push('name é obrigatório');
  const palette = {};
  for (const k of PALETTE_KEYS) {
    const v = data.palette?.[k];
    if (typeof v === 'string' && HEX.test(v)) palette[k] = v;
    else errors.push('palette.' + k + ' precisa ser uma cor #rgb ou #rrggbb');
  }
  errors.push(...svgProblems(data.background, 'background', BG_VIEWBOX, LIMITS.background));
  const agents = {};
  const given = data.agents && typeof data.agents === 'object' && !Array.isArray(data.agents) ? data.agents : null;
  if (!given || !Object.keys(given).length) errors.push('agents precisa ter pelo menos um agent');
  let total = bytes(typeof data.background === 'string' ? data.background : '');
  for (const [id, a] of Object.entries(given || {})) {
    if (!memberIds.includes(id)) {
      errors.push('agents.' + id + ': esse id não existe na equipe (use ' + memberIds.join(', ') + ')');
      continue;
    }
    const label = 'agents.' + id + '.sprite';
    errors.push(...svgProblems(a?.sprite, label, [SPRITE_BOX, SPRITE_BOX], LIMITS.sprite));
    if (typeof a?.sprite === 'string') {
      total += bytes(a.sprite);
      for (const s of STATES)
        if (!new RegExp('data-state\\s*=\\s*["\']' + s + '["\']', 'i').test(a.sprite))
          errors.push(label + ': falta o grupo <g data-state="' + s + '">');
    }
    const at = a?.anchor;
    if (
      !Array.isArray(at) ||
      at.length !== 2 ||
      !at.every((n) => typeof n === 'number' && Number.isFinite(n) && n >= 0 && n <= SPRITE_BOX)
    )
      errors.push('agents.' + id + '.anchor precisa ser [x, y] entre 0 e ' + SPRITE_BOX);
    else agents[id] = { sprite: a.sprite, anchor: [at[0], at[1]] };
  }
  if (total > LIMITS.total) errors.push('a arte inteira passa de ' + Math.round(LIMITS.total / 1024) + ' KB');
  if (errors.length) return { ok: false, art: null, errors };
  return { ok: true, art: { version: VERSION, name, palette, background: data.background, agents }, errors: [] };
}

module.exports = { HUMAN, VERSION, STATES, PALETTE_KEYS, LIMITS, BG_VIEWBOX, SPRITE_BOX, validateVisual };
