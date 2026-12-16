// The DOMPurify filter for generated team art (the second one; electron/shared/team-visual.cjs is the first).
// SVG profile only, no external image, script, foreignObject or handlers; <style> and SMIL stay for the animation.
// <use> stays too (pixel art draws a figure once in <defs> and repeats it), but only pointing inside the same SVG.
import DOMPurify from 'dompurify';

const FORBID_TAGS = ['image', 'foreignObject', 'script', 'iframe', 'embed', 'object', 'a'];
const SMIL = ['animate', 'set', 'animateMotion'];
const purify = DOMPurify(window);
purify.addHook('uponSanitizeAttribute', (_node, data) => {
  if ((data.attrName === 'href' || data.attrName === 'xlink:href') && !/^#[\w-]+$/.test(data.attrValue.trim()))
    data.keepAttr = false;
});

export const sanitizeArt = (svg) =>
  purify.sanitize(svg.replace(/<!\[CDATA\[|\]\]>/g, ''), {
    USE_PROFILES: { svg: true, svgFilters: true },
    ADD_TAGS: ['style', 'use', ...SMIL],
    FORBID_TAGS,
  });
