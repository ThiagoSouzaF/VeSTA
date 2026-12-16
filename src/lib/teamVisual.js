// The generated look of a team, renderer side (pure; the DOMPurify step is injected so this runs in tests too).
// Every piece of art becomes an <img> with a data: URL: an SVG image runs no script and loads nothing from outside.
import shared from '../../electron/shared/team-visual.cjs';

export const { STATES, SPRITE_BOX, validateVisual } = shared;
// How long a sprite shows its "talking" state after a packet leaves or reaches it.
export const TALK_MS = 2500;

// A member's state on the desk -> the sprite state ("talking" wins while a message is in flight).
const SPRITE_OF = { working: 'working', waiting: 'idle', idle: 'idle', stopped: 'idle' };
export const spriteState = (state, talking = false) => (talking ? 'talking' : SPRITE_OF[state] || 'idle');

const SVG_NS = 'xmlns="http://www.w3.org/2000/svg"';
export const dataUrl = (svg) => 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(svg);
// An <img> needs the namespace; a drawing without it is not an image at all.
const withNamespace = (svg) =>
  /^\s*<svg[^>]*\sxmlns\s*=/i.test(svg) ? svg : svg.replace(/^\s*<svg/i, '<svg ' + SVG_NS);

// CSS is the one thing DOMPurify does not read: an @import or a url() to outside goes, a url(#id) stays.
export const scrubCss = (svg) =>
  svg
    .replace(/<!\[CDATA\[|\]\]>/g, '')
    .replace(/@import[^;<]*;?/gi, '')
    .replace(/url\(\s*(?!["']?\s*#)[^)]*\)/gi, 'none');

// The drawing with a <style> that hides the groups of the other states (one image per state).
export function stateSvg(svg, state) {
  const css = '<style>[data-state]:not([data-state="' + state + '"]){display:none}</style>';
  return withNamespace(svg).replace(/^(\s*<svg[^>]*>)/i, '$1' + css);
}
export const stateUrls = (svg) => Object.fromEntries(STATES.map((s) => [s, dataUrl(stateSvg(svg, s))]));

// What the desk draws, or null when the art does not pass (the classic look stays).
// sanitize(svg) -> clean svg string (DOMPurify in the app).
export function prepareArt(art, memberIds, sanitize = (s) => s) {
  const check = validateVisual(art, memberIds);
  if (!check.ok) return { ok: false, errors: check.errors, visual: null };
  const clean = (svg) => scrubCss(sanitize(svg));
  const agents = {};
  for (const [id, a] of Object.entries(check.art.agents))
    agents[id] = { urls: stateUrls(clean(a.sprite)), anchor: a.anchor };
  return {
    ok: true,
    errors: [],
    visual: {
      name: check.art.name,
      palette: check.art.palette,
      background: dataUrl(withNamespace(clean(check.art.background))),
      agents,
    },
  };
}

// Where a wire meets a sprite on the desk: the sprite is a size x size box centred on (cx, cy); the anchor is in 0..160.
export const anchorPoint = ([cx, cy], anchor, size) => [
  cx + ((anchor[0] - SPRITE_BOX / 2) * size) / SPRITE_BOX,
  cy + ((anchor[1] - SPRITE_BOX / 2) * size) / SPRITE_BOX,
];
// Sprite size for a desk of this height.
export const spriteSize = (h) => Math.round(Math.min(150, Math.max(96, h * 0.24)));

// The look shown right now: the generated art when it is saved and on, else null (classic).
export const activeVisual = (team) => (team?.visual?.art && team.visual.enabled ? team.visual : null);
