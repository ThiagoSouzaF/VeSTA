// "Gerar com IA" in the Visual dialog: an AI draws the desk from a request (still the v1 art: scenery + a sprite per
// agent as SVG). Kept here, collapsed, until the generation of scenes (v3) takes its place. Picks the AI and the model,
// takes the request and shows the candidate before it is applied (ArtPreview, see TeamArt).
import { useRef, useState } from 'react';
import { Sparkles } from 'lucide-react';
import { AiPicker } from '../ScheduleFields';
import { ArtPreview } from './TeamArt';

const ORDER = ['claude', 'codex', 'opencode', 'drael'];

export function TeamVisualGenerate({ team, integrations = {}, call, change, setError }) {
  const first = ORDER.find((p) => integrations[p]?.installed) || 'claude';
  const [ai, setAi] = useState({ provider: team.visual?.provider || first, model: team.visual?.model || '' });
  const [request, setRequest] = useState(team.visual?.prompt || '');
  const [phase, setPhase] = useState('idle'); // idle | generating | preview
  const [candidate, setCandidate] = useState(null);
  // A cancelled run still answers later: only the latest run counts.
  const run = useRef(0);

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
  const apply = async () => {
    if (await change('teamVisualApply', { visual: candidate }, 'Visual aplicado')) {
      setCandidate(null);
      setPhase('idle');
    }
  };
  const busy = phase === 'generating';

  return (
    <div className="team-visual-gen-body" data-phase={phase}>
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
          <button className="team-btn ink" data-action="visual-generate" disabled={!request.trim()} onClick={generate}>
            <Sparkles size={14} />
            {candidate ? 'Gerar de novo' : 'Gerar'}
          </button>
        )}
      </div>
      {candidate && !busy && (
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
  );
}
