import { useEffect, useState } from 'react';
import { AlertTriangle, Pencil, RotateCcw, Save, Undo2 } from 'lucide-react';
import { Markdown } from '../Markdown';
import { languageOf, previewKind } from '../../lib/files';
import { CodeEditor } from './CodeEditor';
import { HtmlPreview } from './HtmlPreview';

const TABS = [
  ['code', 'Código'],
  ['preview', 'Prévia'],
];

// The open file: Código / Prévia tabs (for .md and .html), editing with Save and Discard, and the disk-changed notice.
export function FileView({ of }) {
  const { path, file, draft, setDraft, editing, setEditing, dirty, error, loading, saving, stale } = of;
  const preview = path ? previewKind(path) : null;
  const [tab, setTab] = useState('code');
  useEffect(() => {
    setTab('code');
  }, [path]);

  if (!path) return <div className="fv-empty">Escolha um arquivo na árvore para ver o conteúdo.</div>;

  const body = () => {
    if (loading) return <div className="fv-note">Abrindo…</div>;
    if (!file) return <div className="fv-note is-error">{error || 'Não foi possível abrir o arquivo.'}</div>;
    if (tab === 'preview' && preview === 'markdown')
      return (
        <div className="fv-preview" data-testid="preview-markdown">
          <Markdown text={draft} />
        </div>
      );
    if (tab === 'preview' && preview === 'html') return <HtmlPreview html={draft} />;
    return <CodeEditor value={draft} onChange={editing ? setDraft : undefined} language={languageOf(path)} />;
  };

  return (
    <div
      className="file-view"
      onKeyDown={(e) => {
        if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === 's') {
          e.preventDefault();
          if (editing && dirty && !saving) of.save();
        }
      }}
    >
      <div className="fv-bar">
        <span className="fv-name" title={path}>
          {path.split('/').pop()}
        </span>
        {dirty && <span className="fv-dirty">não salvo</span>}
        {preview && file && (
          <div className="fv-tabs" role="tablist">
            {TABS.map(([id, label]) => (
              <button
                key={id}
                type="button"
                role="tab"
                aria-selected={tab === id}
                className={tab === id ? 'is-on' : ''}
                onClick={() => setTab(id)}
              >
                {label}
              </button>
            ))}
          </div>
        )}
        <div className="fv-actions">
          {file && !editing && tab === 'code' && (
            <button type="button" className="fv-btn" onClick={() => setEditing(true)}>
              <Pencil size={13} /> Editar
            </button>
          )}
          {file && editing && (
            <>
              <button type="button" className="fv-btn is-primary" disabled={!dirty || saving} onClick={() => of.save()}>
                <Save size={13} /> Salvar
              </button>
              <button type="button" className="fv-btn" onClick={of.discard}>
                <Undo2 size={13} /> {dirty ? 'Descartar' : 'Sair da edição'}
              </button>
            </>
          )}
        </div>
      </div>
      {stale != null && (
        <div className="fv-warn" role="alert">
          <AlertTriangle size={14} />
          <span>Este arquivo mudou no disco depois que foi aberto.</span>
          <button type="button" className="fv-btn" onClick={of.reload}>
            <RotateCcw size={13} /> Recarregar
          </button>
          {dirty && (
            <button type="button" className="fv-btn" onClick={() => of.save({ force: true })}>
              Salvar mesmo assim
            </button>
          )}
        </div>
      )}
      {error && file && <div className="fv-note is-error">{error}</div>}
      <div className="fv-body">{body()}</div>
    </div>
  );
}
