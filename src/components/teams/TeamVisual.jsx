// "Visual": an AI draws the desk of the team (scenery + a sprite per agent) from a request. The dialog picks the AI and
// the model, takes the request, shows the candidate before it is applied, and switches the saved look between Clássico
// and Gerado. Nothing here draws the art itself: ArtPreview and the desk show it as <img> (see TeamArt).
import { useEffect, useRef, useState } from 'react';
import { Sparkles, X } from 'lucide-react';
import { AiPicker } from '../ScheduleFields';
import { ArtPreview, useTeamArt } from './TeamArt';

const ORDER = ['claude', 'codex', 'opencode', 'drael'];

export function TeamVisual({ team, integrations = {}, call, setData, notify, onClose }) {
  const first = ORDER.find((p) => integrations[p]?.installed) || 'claude';
  const [ai, setAi] = useState({ provider: team.visual?.provider || first, model: team.visual?.model || '' });
  const [request, setRequest] = useState(team.visual?.prompt || '');
  const [phase, setPhase] = useState('idle'); // idle | generating | preview
  const [candidate, setCandidate] = useState(null);
  const [error, setError] = useState('');
  // A cancelled run still answers later: only the latest run counts.
  const run = useRef(0);
  const { warn } = useTeamArt(team);
  useEffect(() => {
    const esc = (e) => e.key === 'Escape' && onClose();
    window.addEventListener('keydown', esc);
    return () => window.removeEventListener('keydown', esc);
  }, [onClose]);

  const generate = async () => {
    const mine = ++run.current;
    setPhase('generating');
    setError('');
    try {
      const r = await call('teamVisualGenerate', { id: team.id, ...ai, prompt: request });
      if (run.current !== mine) return;
      setCandidate(r.visual);
      setPhase('preview');
    } catch (e) {
      if (run.current !== mine) return;
      setError(e?.message || 'Não foi possível gerar o visual.');
      setPhase(candidate ? 'preview' : 'idle');
    }
  };
  const cancel = () => {
    run.current++;
    setPhase(candidate ? 'preview' : 'idle');
  };
  const change = async (method, args, message) => {
    try {
      setData(await call(method, { id: team.id, ...args }));
      if (message) notify(message);
      return true;
    } catch (e) {
      setError(e?.message || 'Não deu certo.');
      return false;
    }
  };
  const apply = async () => {
    if (await change('teamVisualApply', { visual: candidate }, 'Visual aplicado')) {
      setCandidate(null);
      setPhase('idle');
    }
  };
  const saved = team.visual;
  const busy = phase === 'generating';

  return (
    <div className="team-visual-back" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="team-visual" role="dialog" aria-modal="true" aria-label="Visual da equipe" data-phase={phase}>
        <header>
          <h2>
            <Sparkles size={15} /> Visual da equipe
          </h2>
          <button className="team-btn icon" aria-label="Fechar" onClick={onClose}>
            <X size={14} />
          </button>
        </header>
        <p className="team-visual-lead">
          Uma IA desenha o cenário e um personagem para cada agent, pelos nomes e papéis. Os fios, as mensagens e os
          textos continuam sendo do VeSTA. Se a arte vier quebrada, a mesa volta ao visual clássico.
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
            <span>{saved.art?.name}</span>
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

        <div className="team-visual-ai">
          <span>IA que desenha</span>
          <AiPicker
            label="IA que desenha o visual"
            provider={ai.provider}
            model={ai.model}
            integrations={integrations}
            keepCurrent={false}
            onChange={(patch) => setAi((a) => ({ ...a, ...(patch.provider ? { model: '' } : {}), ...patch }))}
          />
        </div>
        <label className="team-field team-visual-request">
          <span>PEDIDO</span>
          <textarea
            aria-label="Pedido do visual"
            rows={2}
            maxLength={500}
            placeholder="gere um visual cyberpunk pra minha equipe"
            value={request}
            disabled={busy}
            onChange={(e) => setRequest(e.target.value)}
          />
        </label>
        <div className="team-visual-actions">
          {busy ? (
            <>
              <span className="team-visual-wait" role="status">
                Gerando… a IA está desenhando (pode levar alguns minutos)
              </span>
              <button className="team-btn" data-action="visual-cancel" onClick={cancel}>
                Cancelar
              </button>
            </>
          ) : (
            <button
              className="team-btn ink"
              data-action="visual-generate"
              disabled={!request.trim()}
              onClick={generate}
            >
              <Sparkles size={14} />
              {candidate ? 'Gerar de novo' : 'Gerar'}
            </button>
          )}
        </div>
        {error && (
          <p className="team-visual-error" role="alert" data-visual="error">
            {error}
          </p>
        )}

        {candidate && phase !== 'generating' && (
          <section className="team-visual-preview" aria-label="Prévia">
            <ArtPreview team={team} visual={candidate} />
            <div className="team-visual-actions">
              <b>{candidate.art.name}</b>
              <button className="team-btn ink" data-action="visual-apply" onClick={apply}>
                Aplicar
              </button>
              <button
                className="team-btn"
                data-action="visual-discard"
                onClick={() => {
                  setCandidate(null);
                  setPhase('idle');
                }}
              >
                Descartar
              </button>
            </div>
          </section>
        )}
      </div>
    </div>
  );
}
