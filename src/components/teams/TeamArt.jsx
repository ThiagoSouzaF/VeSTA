// The generated look of a team, drawn on the desk: the scenery and one sprite per agent as <img> with data: URLs (never
// injected as markup). The pieces here are shared by the desk (TeamStage) and the preview of the dialog (TeamVisual).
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

// A still preview of a candidate: the scenery and the sprites where the members sit on the desk.
export function ArtPreview({ team, visual }) {
  const ids = [HUMAN, ...team.members.map((m) => m.id)];
  const { visual: made } = useMemo(() => {
    const agents = Object.fromEntries(Object.entries(visual.art.agents).filter(([id]) => ids.includes(id)));
    const r = prepareArt({ ...visual.art, agents }, ids, sanitizeArt);
    return { visual: r.ok ? r.visual : null };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- per candidate
  }, [visual]);
  if (!made) return <p className="team-visual-error">A arte gerada não passou na verificação.</p>;
  const at = (id) => (id === HUMAN ? { x: 0.5, y: 0.14 } : team.members.find((m) => m.id === id) || { x: 0.5, y: 0.5 });
  return (
    <div className="team-art-preview" data-art="preview" style={artVars(made.palette)}>
      <img className="team-art-bg" alt="" src={made.background} />
      {Object.entries(made.agents).map(([id, a]) => (
        <img
          key={id}
          className="team-art-still"
          data-agent={id}
          alt=""
          src={a.urls.idle}
          style={{ left: at(id).x * 100 + '%', top: at(id).y * 100 + '%' }}
        />
      ))}
    </div>
  );
}
