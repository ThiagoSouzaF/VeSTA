// The generated look of a team, drawn on the desk: the scenery and one sprite per agent as <img> with data: URLs (never
// injected as markup). A v1 art saved before keeps working; it is no longer generated (the scenes are: scene-gen).
import { useMemo } from 'react';
import { HUMAN } from '../../lib/teams';
import { STATES, activeVisual, prepareArt } from '../../lib/teamVisual';
import { sanitizeArt } from '../../lib/teamVisualSanitize';

// The art of a team ready to draw: { visual, warn }. visual is null for the classic look (no art, off, or refused:
// then `warn` says why). An agent that left the team after the art was made is simply left out.
export function useTeamArt(team) {
  const saved = activeVisual(team);
  return useMemo(() => {
    if (!saved) return { visual: null, warn: '' };
    const ids = [HUMAN, ...team.members.map((m) => m.id)];
    const agents = Object.fromEntries(Object.entries(saved.art.agents || {}).filter(([id]) => ids.includes(id)));
    const made = prepareArt({ ...saved.art, agents }, ids, sanitizeArt);
    return made.ok
      ? { visual: made.visual, warn: '' }
      : { visual: null, warn: 'O visual gerado não passou na verificação; mostrando o visual clássico.' };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only the art and the members' ids matter
  }, [saved?.art, saved?.createdAt, team.members.map((m) => m.id).join('|')]);
}

// A sprite's three states as stacked images; the CSS shows the one in `data-sprite`.
export function SpriteImgs({ urls, onBroken }) {
  return STATES.map((s) => (
    <img key={s} className="spr" data-s={s} src={urls[s]} alt="" draggable={false} onError={onBroken} />
  ));
}

// The palette as CSS variables (checked #rgb / #rrggbb colours).
export const artVars = (p) => ({
  '--art-bg': p.bg,
  '--art-fg': p.fg,
  '--art-accent': p.accent,
  '--art-wire': p.wire,
  '--art-wire-hot': p.wireHot,
  '--art-packet': p.packet,
});
