// The DOMPurify filter for generated team art (the second one; electron/shared/team-visual.cjs is the first).
// SVG profile only, no external image, script, foreignObject or handlers; <style> and SMIL stay for the animation.
import DOMPurify from 'dompurify';

const FORBID_TAGS = ['image', 'foreignObject', 'script', 'iframe', 'embed', 'object', 'a'];
const SMIL = ['animate', 'set', 'animateMotion'];

export const sanitizeArt = (svg) =>
  DOMPurify.sanitize(svg.replace(/<!\[CDATA\[|\]\]>/g, ''), {
    USE_PROFILES: { svg: true, svgFilters: true },
    ADD_TAGS: ['style', ...SMIL],
    FORBID_TAGS,
  });
