// "Gerar com IA" in the Visual dialog: an AI makes the team's scene in rounds (electron/teams/scene-gen.cjs). The
// person writes the request and picks the starting style (a ready-made one or from scratch), the AI and how many
// rounds; the progress comes live (round k of N, "IA desenhando" / "VeSTA conferindo", the last capture and its
// measures) through `team-scene-gen` events; at the end the candidate runs in a live preview just like the desk
// (TeamScene on vesta-scene://draft/<token>) until it is applied or discarded.
import { useEffect, useRef, useState } from 'react';
import { Sparkles } from 'lucide-react';
import { api } from '../../lib/api';
import { AiPicker } from '../ScheduleFields';
import { TeamScene } from './TeamScene';
import { PRESETS } from '../../lib/teamScene';

const ORDER = ['claude', 'codex', 'opencode'];
const ROUNDS = [1, 2, 3, 4, 5];
const noop = () => {};

export function TeamSceneGenerate({ team, integrations = {}, call, setData, notify, setError }) {
  const first = ORDER.find((p) => integrations[p]?.installed) || 'claude';
  const saved = team.visual?.kind === 'scene' ? team.visual : null;
  const [ai, setAi] = useState({
    provider: ORDER.includes(saved?.provider) ? saved.provider : first,
    model: saved?.model || '',
  });
  const [request, setRequest] = useState(saved?.prompt || '');
  const [base, setBase] = useState('cyberpunk');
  const [rounds, setRounds] = useState(3);
  const [gen, setGen] = useState(null);
  const [previewFailed, setPreviewFailed] = useState(false);
  const live = useRef(null);

  // The generation goes on with the dialog closed: its state is asked again on open and follows the events.
  useEffect(() => {
    let live = true;
    call('teamSceneGenStatus', { id: team.id })
      .then((r) => live && r?.gen && setGen(r.gen))
      .catch(noop);
    const off = api?.onEvent((e) => {
      if (e.type === 'team-scene-gen' && e.teamId === team.id) setGen(e.gen);
    });
    return () => {
      live = false;
      off?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- per team (call is a new function on each render)
  }, [team.id]);
  useEffect(() => setPreviewFailed(false), [gen?.candidate?.url]);
  useEffect(() => {
    if (gen?.status === 'error') setError(gen.error);
  }, [gen?.status, gen?.error, setError]);

  const busy = gen?.status === 'running';
  // The dialog is long: the progress (then the preview) comes into view when a generation starts or ends.
  useEffect(() => {
    if (gen?.status) live.current?.scrollIntoView?.({ block: 'end' });
  }, [gen?.status]);
  const start = async () => {
    setError('');
    try {
      const r = await call('teamSceneGenStart', {
        id: team.id,
        prompt: request,
        base: base === 'zero' ? null : base,
        rounds,
        ...ai,
      });
      setGen(r.gen);
    } catch (e) {
      setError(e?.message || 'Não foi possível começar a gerar.');
    }
  };
  const cancel = () => call('teamSceneGenCancel', { id: team.id }).catch(noop);
  const discard = async () => {
    await call('teamSceneGenDiscard', { id: team.id }).catch(noop);
    setGen(null);
  };
  const apply = async () => {
    setError('');
    try {
      setData(await call('teamSceneGenApply', { id: team.id, genId: gen.genId }));
      notify('Cena "' + gen.candidate.name + '" aplicada');
      setGen(null);
    } catch (e) {
      setError(e?.message || 'Não foi possível aplicar a cena.');
    }
  };
  const candidate = gen?.status === 'done' ? gen.candidate : null;

  return (
    <div className="team-visual-gen-body" data-phase={gen?.status || 'idle'} ref={live}>
      <p className="team-visual-lead">
        A IA escreve a cena, o VeSTA roda e fotografa cada rodada, e a IA olha as capturas e corrige. Ela só pode editar
        a cena, sem comandos nem internet.
      </p>
      <label className="team-field team-visual-request">
        <span>PEDIDO</span>
        <textarea
          aria-label="Pedido da cena"
          rows={2}
          maxLength={500}
          placeholder="uma redação de jornal dos anos 40, em preto e branco, com máquinas de escrever"
          value={request}
          disabled={busy}
          onChange={(e) => setRequest(e.target.value)}
        />
      </label>
      <div className="team-visual-ai">
        <span>PONTO DE PARTIDA</span>
        <div className="team-scene-gen-bases" role="radiogroup" aria-label="Estilo base">
          {[...PRESETS.map((p) => [p.id, p.name]), ['zero', 'Do zero']].map(([id, name]) => (
            <button
              key={id}
              type="button"
              role="radio"
              aria-checked={base === id}
              data-base={id}
              className={base === id ? 'on' : ''}
              disabled={busy}
              onClick={() => setBase(id)}
            >
              {name}
            </button>
          ))}
        </div>
      </div>
      <div className="team-visual-ai">
        <span>IA QUE DESENHA</span>
        <AiPicker
          label="IA que desenha a cena"
          provider={ai.provider}
          model={ai.model}
          integrations={{ ...integrations, drael: { installed: false } }}
          keepCurrent={false}
          onChange={(patch) => setAi((a) => ({ ...a, ...(patch.provider ? { model: '' } : {}), ...patch }))}
        />
      </div>
      <div className="team-scene-gen-rounds" role="radiogroup" aria-label="Rodadas">
        <span className="team-visual-ai">RODADAS</span>
        {ROUNDS.map((n) => (
          <button
            key={n}
            type="button"
            role="radio"
            aria-checked={rounds === n}
            data-rounds={n}
            className={rounds === n ? 'on' : ''}
            disabled={busy}
            onClick={() => setRounds(n)}
          >
            {n}
          </button>
        ))}
      </div>
      <div className="team-visual-actions">
        {busy ? (
          <>
            <span className="team-visual-wait" role="status">
              Gerando… cada rodada leva alguns minutos
            </span>
            <button className="team-btn" data-action="scene-gen-cancel" onClick={cancel}>
              Cancelar
            </button>
          </>
        ) : (
          <button className="team-btn ink" data-action="scene-gen-start" disabled={!request.trim()} onClick={start}>
            <Sparkles size={14} />
            {candidate ? 'Gerar de novo' : 'Gerar'}
          </button>
        )}
      </div>
      {gen && gen.status !== 'cancelled' && (busy || gen.measures?.length > 0) && (
        <section
          className="team-scene-gen-progress"
          aria-label="Progresso da geração"
          data-gen={gen.status}
          data-round={gen.round}
          data-phase={gen.phase || ''}
        >
          {gen.thumb ? <img src={gen.thumb} alt="Última captura" /> : <div className="blank" />}
          <div>
            <b>
              Rodada {gen.round} de {gen.rounds}
              {gen.phaseLabel ? ' · ' + gen.phaseLabel : gen.status === 'done' ? ' · pronta' : ''}
            </b>
            <div className="team-scene-gen-steps" aria-hidden="true">
              {Array.from({ length: gen.rounds }, (_, i) => (
                <i
                  key={i}
                  className={
                    i + 1 < gen.round || (!busy && i + 1 <= gen.round) ? 'done' : i + 1 === gen.round ? 'now' : ''
                  }
                />
              ))}
            </div>
            {!gen.vision && <small>Esta IA não recebe imagens: ela corrige só pelas medidas.</small>}
            {gen.history?.length > 0 && (
              <ol className="team-scene-gen-history" data-gen="history" aria-label="O que a IA fez em cada rodada">
                {gen.history.map((h) => (
                  <li key={h.round} data-changed={h.changed ? 'yes' : 'no'} data-insisted={h.insisted ? 'yes' : 'no'}>
                    <b>Rodada {h.round}</b>
                    {' · '}
                    {h.error
                      ? 'erro'
                      : h.changed
                        ? 'alterou scene.html'
                        : busy && h.round === gen.round
                          ? 'em andamento'
                          : 'não alterou nada'}
                    {h.insisted ? ' (precisou insistir)' : ''}
                    {h.seconds ? ' · ' + h.seconds + ' s' : ''}
                    {(h.error || h.reply) && <span>{h.error || h.reply}</span>}
                  </li>
                ))}
              </ol>
            )}
            {gen.measures?.length > 0 && (
              <ul data-gen="measures">
                {gen.measures.map((l, i) => (
                  <li key={i}>{l}</li>
                ))}
              </ul>
            )}
          </div>
        </section>
      )}
      {gen?.status === 'cancelled' && (
        <p className="team-visual-lead" data-gen="cancelled">
          Geração cancelada. O visual de antes foi mantido.
        </p>
      )}
      {candidate && (
        <section className="team-visual-preview team-scene-gen-preview" aria-label="Prévia">
          {previewFailed ? (
            <p className="team-visual-error">A prévia não respondeu.</p>
          ) : (
            <TeamScene
              team={team}
              focus={null}
              onFocus={noop}
              onTalk={noop}
              onMerge={noop}
              scene={{ url: candidate.url, key: candidate.url, name: candidate.name, preset: null }}
              onFail={() => setPreviewFailed(true)}
            />
          )}
          {gen.note && <p className="team-visual-lead">{gen.note}</p>}
          <div className="team-visual-actions">
            <b>
              {candidate.name} · rodada {candidate.round}
            </b>
            <button className="team-btn ink" data-action="scene-gen-apply" onClick={apply}>
              Aplicar
            </button>
            <button className="team-btn" data-action="scene-gen-discard" onClick={discard}>
              Descartar
            </button>
          </div>
        </section>
      )}
    </div>
  );
}
