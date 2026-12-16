import { useEffect, useRef, useState } from 'react';
import { FolderTree, RefreshCw, Search, X } from 'lucide-react';
import { FILES_MAX, FILES_MIN } from '../../hooks/useFilesPanel';
import { FileTree } from './FileTree';
import { FileView } from './FileView';
import { useOpenFile } from './useOpenFile';
import { useTree } from './useTree';

// Draggable divider between the conversation and the panel: the panel takes what is left of the pointer.
function Splitter({ width, setWidth }) {
  const [drag, setDrag] = useState(false);
  const onPointerDown = (e) => {
    e.currentTarget.setPointerCapture(e.pointerId);
    setDrag(true);
  };
  const widthAt = (e) => e.currentTarget.parentElement.getBoundingClientRect().right - e.clientX;
  return (
    <div
      className={'files-split' + (drag ? ' is-drag' : '')}
      role="separator"
      aria-orientation="vertical"
      aria-label="Largura do painel de arquivos"
      aria-valuemin={FILES_MIN}
      aria-valuemax={FILES_MAX}
      aria-valuenow={width}
      tabIndex={0}
      data-testid="files-split"
      onPointerDown={onPointerDown}
      onPointerMove={(e) => drag && setWidth(widthAt(e), false)}
      onPointerUp={(e) => {
        setDrag(false);
        setWidth(widthAt(e));
      }}
      onKeyDown={(e) => {
        if (e.key === 'ArrowLeft') setWidth(width + 24);
        if (e.key === 'ArrowRight') setWidth(width - 24);
      }}
    />
  );
}

// Project files next to the conversation: the tree on top, the open file below. `running` falling to false (the AI
// finished its answer) refreshes the tree and the open file.
export function FilesPanel({ chat, project, running, width, setWidth, onClose }) {
  const hasFolder = !!(chat.projectId || chat.workdir);
  const tree = useTree(chat.id, hasFolder);
  const of = useOpenFile(chat.id);
  const [filter, setFilter] = useState('');
  const wasRunning = useRef(running);
  useEffect(() => {
    if (wasRunning.current && !running && hasFolder) {
      tree.reload();
      of.refresh();
    }
    wasRunning.current = running;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [running]);
  useEffect(() => setFilter(''), [chat.id]);

  const refresh = () => {
    tree.reload();
    of.refresh();
  };
  return (
    <>
      <Splitter width={width} setWidth={setWidth} />
      <aside className="files-panel" style={{ width }} data-testid="files-panel" aria-label="Arquivos do projeto">
        <div className="fp-head">
          <FolderTree size={15} />
          <span className="fp-title">Arquivos{project ? ' · ' + project.name : ''}</span>
          {hasFolder && (
            <button
              type="button"
              className="fp-icon"
              aria-label="Atualizar arquivos"
              title="Atualizar"
              onClick={refresh}
            >
              <RefreshCw size={14} />
            </button>
          )}
          <button
            type="button"
            className="fp-icon"
            aria-label="Fechar arquivos"
            title="Fechar (Ctrl+Shift+E)"
            onClick={onClose}
          >
            <X size={15} />
          </button>
        </div>
        {!hasFolder ? (
          <div className="fp-empty" data-testid="files-no-project">
            <strong>Esta conversa não tem uma pasta de projeto.</strong>
            <span>
              No Espaço pessoal não há arquivos para mostrar. Abra uma conversa de um projeto para ver e editar os
              arquivos dele aqui.
            </span>
          </div>
        ) : (
          <>
            <label className="fp-filter">
              <Search size={13} />
              <input
                value={filter}
                onChange={(e) => setFilter(e.target.value)}
                placeholder="Filtrar por nome"
                aria-label="Filtrar arquivos por nome"
              />
            </label>
            <div className="fp-tree">
              <FileTree
                dirs={tree.dirs}
                expanded={tree.expanded}
                selected={of.path}
                filter={filter}
                onToggle={tree.toggle}
                onOpen={of.open}
              />
            </div>
            <FileView of={of} />
          </>
        )}
      </aside>
    </>
  );
}
