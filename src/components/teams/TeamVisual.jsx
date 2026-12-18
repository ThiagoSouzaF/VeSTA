// "Visual": the look of the team's desk. Ready-made styles (free scenes, visual v3) apply at once, without an AI; the
// saved look switches between Clássico and Gerado or goes. "Gerar com IA" makes a scene of the team's own in rounds
// (TeamSceneGenerate). The desk draws the scene (TeamScene); here only the candidate's preview.
import { useLayoutEffect, useState } from 'react';
import { Sparkles, X } from 'lucide-react';
import { TeamSceneGenerate } from './TeamSceneGenerate';
import { useTeamArt } from './TeamArt';
import { PRESETS, normalizeSceneVisual } from '../../lib/teamScene';
import { SCENE_THUMBS } from '../../lib/sceneThumbs';

export function TeamVisual({ team, integrations = {}, call, setData, notify, onClose }) {
  const [error, setError] = useState('');
  const { warn } = useTeamArt(team);
  // Attached at commit (not after paint): an Escape right after the dialog opens or re-renders still closes it.
  useLayoutEffect(() => {
    const esc = (e) => e.key === 'Escape' && onClose();
    window.addEventListener('keydown', esc);
    return () => window.removeEventListener('keydown', esc);
  }, [onClose]);

  const change = async (method, args, message) => {
    setError('');
    try {
      setData(await call(method, { id: team.id, ...args }));
      if (message) notify(message);
      return true;
    } catch (e) {
      setError(e?.message || 'Não deu certo.');
      return false;
    }
  };
  const saved = team.visual;
  const scene = normalizeSceneVisual(saved);
  const current = scene?.enabled ? scene.preset : null;

  return (
    <div className="team-visual-back" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="team-visual" role="dialog" aria-modal="true" aria-label="Visual da equipe">
        <header>
          <h2>
            <Sparkles size={15} /> Visual da equipe
          </h2>
          <button className="team-btn icon" aria-label="Fechar" onClick={onClose}>
            <X size={14} />
          </button>
        </header>
        <p className="team-visual-lead">
          Uma cena animada ocupa a mesa: cada agent vira um personagem que mostra o que está fazendo. Os nomes, os fios
          e as mensagens continuam sendo do VeSTA. Se a cena não responder, a mesa volta ao visual clássico.
        </p>

        {saved && (
          <div className="team-visual-mode" role="radiogroup" aria-label="Visual da mesa">
            {[
              [false, 'Clássico'],
              [true, 'Gerado'],
            ].map(([on, label]) => (
              <button
                key={label}
                role="radio"
                aria-checked={!!saved.enabled === on}
                data-mode={on ? 'generated' : 'classic'}
                className={!!saved.enabled === on ? 'on' : ''}
                onClick={() => !!saved.enabled !== on && change('teamVisualToggle', { enabled: on })}
              >
                {label}
              </button>
            ))}
            <span>{scene ? scene.name : saved.art?.name}</span>
            <button
              className="team-visual-clear"
              data-action="visual-clear"
              onClick={() => change('teamVisualClear', {}, 'Visual removido')}
            >
              Remover o visual
            </button>
          </div>
        )}
        {warn && <p className="team-visual-error">{warn}</p>}

        <section className="team-visual-presets" aria-label="Estilos prontos">
          <h3>Estilos prontos</h3>
          <div className="team-visual-grid">
            {PRESETS.map((p) => (
              <button
                key={p.id}
                className={'team-visual-preset' + (current === p.id ? ' on' : '')}
                data-preset={p.id}
                aria-pressed={current === p.id}
                title={p.description}
                onClick={() => change('teamVisualPreset', { preset: p.id }, 'Estilo "' + p.name + '" aplicado')}
              >
                <img src={SCENE_THUMBS[p.id]} alt="" draggable={false} />
                <b>{p.name}</b>
                <small>{p.description}</small>
              </button>
            ))}
          </div>
        </section>

        <section className="team-visual-gen team-visual-presets" data-slot="generate" aria-label="Gerar com IA">
          <h3>Gerar com IA</h3>
          <TeamSceneGenerate
            team={team}
            integrations={integrations}
            call={call}
            setData={setData}
            notify={notify}
            setError={setError}
          />
        </section>

        {error && (
          <p className="team-visual-error" role="alert" data-visual="error">
            {error}
          </p>
        )}
      </div>
    </div>
  );
}
