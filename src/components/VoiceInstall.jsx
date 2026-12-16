import { useEffect, useState } from 'react';
import { Download, LoaderCircle } from 'lucide-react';
import { api } from '../lib/api';
import { installLabel } from '../lib/voice';

// Choose a model and download the local voice engine. Progress comes as `voice-install` events from the main process.
export function VoiceInstall({ call, status, onDone }) {
  const [model, setModel] = useState('base');
  const [progress, setProgress] = useState(null);
  useEffect(() => {
    if (!api) return;
    return api.onEvent((e) => {
      if (e.type === 'voice-install') setProgress(e.stage === 'done' || e.stage === 'error' ? null : e);
    });
  }, []);
  const busy = !!progress || status.installing;
  const install = async () => {
    setProgress({ stage: 'runtime', done: 0, total: 0 });
    try {
      onDone(await call('voiceInstall', { model }));
    } catch {
      /* already reported through the toast */
    } finally {
      setProgress(null);
    }
  };
  const pct = progress?.total ? Math.min(100, Math.round((progress.done / progress.total) * 100)) : null;
  return (
    <div className="voice-install">
      <div className="voice-models" role="radiogroup" aria-label="Modelo de voz">
        {status.models.map((m) => (
          <button
            key={m.id}
            type="button"
            role="radio"
            aria-checked={model === m.id}
            className={'voice-model ' + (model === m.id ? 'on' : '')}
            disabled={busy}
            onClick={() => setModel(m.id)}
          >
            <b>
              {m.label} · ~{Math.round(m.size / 1e6)} MB
            </b>
            <span>{m.note}</span>
          </button>
        ))}
      </div>
      {busy ? (
        <div className="voice-progress" role="status">
          <div className="voice-bar">
            <i style={{ width: (pct ?? 4) + '%' }} />
          </div>
          <span>
            <LoaderCircle size={12} className="spin" /> {installLabel(progress)}
            {pct != null ? ' · ' + pct + '%' : ''}
          </span>
        </div>
      ) : (
        <button type="button" className="primary-button" data-action="voice-install" onClick={install}>
          <Download size={15} />
          Baixar e instalar
        </button>
      )}
    </div>
  );
}
