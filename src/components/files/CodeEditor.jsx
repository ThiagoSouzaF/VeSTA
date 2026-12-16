import { useMemo } from 'react';
import { highlightCode } from '../../lib/files';

// Past this size the highlight is skipped so typing in a huge file stays smooth.
const HIGHLIGHT_LIMIT = 200000;

// Light editor: a transparent textarea over a highlighted <pre>. Both live in one scroll box and share font, padding
// and size, so they scroll together. Without `onChange` it is a read-only viewer.
export function CodeEditor({ value, onChange, language }) {
  const html = useMemo(() => highlightCode(value, value.length > HIGHLIGHT_LIMIT ? null : language), [value, language]);
  const lines = useMemo(() => {
    let n = 1;
    for (let i = value.indexOf('\n'); i !== -1; i = value.indexOf('\n', i + 1)) n++;
    return Array.from({ length: n }, (_, i) => i + 1).join('\n');
  }, [value]);
  const onKeyDown = (e) => {
    // Tab types two spaces instead of leaving the field.
    if (e.key !== 'Tab' || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
    e.preventDefault();
    const t = e.target;
    t.setRangeText('  ', t.selectionStart, t.selectionEnd, 'end');
    onChange(t.value);
  };
  return (
    <div className="code-editor" data-testid="code-editor" data-editable={!!onChange}>
      <div className="code-gutter" aria-hidden="true">
        {lines}
      </div>
      <div className="code-body">
        <pre className="code-pre hljs" aria-hidden={!!onChange}>
          <code data-testid="code-highlight" dangerouslySetInnerHTML={{ __html: html + '\n' }} />
        </pre>
        {onChange && (
          <textarea
            className="code-input"
            aria-label="Conteúdo do arquivo"
            value={value}
            spellCheck={false}
            wrap="off"
            autoCapitalize="off"
            autoCorrect="off"
            onChange={(e) => onChange(e.target.value)}
            onKeyDown={onKeyDown}
          />
        )}
      </div>
    </div>
  );
}
