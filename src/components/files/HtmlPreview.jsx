import { useEffect, useState } from 'react';
import { Play } from 'lucide-react';
import { previewDocument, previewSandbox } from '../../lib/files';
import { filesCall } from './filesApi';

// HTML preview in an isolated frame. Without scripts: a `srcdoc` frame with an empty sandbox. With scripts: the same
// document parked in the main process and loaded from vesta-preview:// (a srcdoc frame would inherit the app's CSP and
// never run an inline script), under sandbox="allow-scripts", never allow-same-origin.
export function HtmlPreview({ html }) {
  const [scripts, setScripts] = useState(false);
  const [url, setUrl] = useState(null);
  const [error, setError] = useState('');
  useEffect(() => {
    if (!scripts) return setUrl(null);
    let alive = true;
    setUrl(null);
    filesCall('filePreview', { html: previewDocument(html, true) })
      .then((r) => alive && setUrl(r.url))
      .catch((e) => alive && setError(e.message));
    return () => {
      alive = false;
    };
  }, [scripts, html]);
  return (
    <div className="fv-html">
      <div className="fv-html-note">
        <span>
          Prévia isolada: {scripts ? 'scripts permitidos' : 'scripts desligados'}, nada carrega da rede. Arquivos
          relativos (CSS e imagens) não aparecem aqui.
        </span>
        <button type="button" className="fv-btn" onClick={() => setScripts((s) => !s)}>
          <Play size={13} /> {scripts ? 'Bloquear scripts' : 'Permitir scripts'}
        </button>
      </div>
      {error && <div className="fv-note is-error">{error}</div>}
      {(!scripts || url) && (
        <iframe
          key={scripts ? 'js' : 'static'}
          title="Prévia do HTML"
          data-testid="preview-html"
          sandbox={previewSandbox(scripts)}
          {...(scripts ? { src: url } : { srcDoc: previewDocument(html, false) })}
        />
      )}
    </div>
  );
}
