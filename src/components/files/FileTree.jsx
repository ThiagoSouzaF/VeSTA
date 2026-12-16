import {
  ChevronDown,
  ChevronRight,
  File,
  FileCode,
  FileCog,
  FileImage,
  FileText,
  Folder,
  FolderOpen,
} from 'lucide-react';
import { fileKind, formatSize } from '../../lib/files';

const ICONS = { code: FileCode, config: FileCog, doc: FileText, image: FileImage, file: File };

function Row({ entry, depth, expanded, selected, onToggle, onOpen }) {
  const isDir = entry.type === 'dir';
  const open = isDir && expanded.has(entry.path);
  const Icon = isDir ? (open ? FolderOpen : Folder) : ICONS[fileKind(entry.name)] || File;
  const title = entry.blocked
    ? 'Atalho que sai da pasta do projeto: não abre'
    : entry.heavy
      ? 'Listada, mas não aberta sozinha'
      : entry.path;
  const cls =
    'ft-row' + (selected === entry.path ? ' is-selected' : '') + (entry.heavy || entry.blocked ? ' is-dim' : '');
  return (
    <button
      type="button"
      role="treeitem"
      aria-expanded={isDir ? open : undefined}
      aria-selected={selected === entry.path}
      className={cls}
      style={{ paddingLeft: 6 + depth * 14 }}
      data-path={entry.path}
      data-type={entry.type}
      title={title}
      disabled={!!entry.blocked}
      onClick={() => (isDir ? onToggle(entry.path) : onOpen(entry.path))}
    >
      <span className="ft-chev">{isDir ? open ? <ChevronDown size={12} /> : <ChevronRight size={12} /> : null}</span>
      <Icon size={14} className="ft-icon" />
      <span className="ft-name">{entry.name}</span>
      {!isDir && <span className="ft-size">{formatSize(entry.size)}</span>}
    </button>
  );
}

const Note = ({ children, depth = 0, error }) => (
  <div className={'ft-note' + (error ? ' is-error' : '')} style={{ paddingLeft: 6 + depth * 14 }}>
    {children}
  </div>
);

// The project tree: folders open on demand. With a filter it lists, flat, the loaded entries whose name matches.
export function FileTree({ dirs, expanded, selected, filter, onToggle, onOpen }) {
  const root = dirs[''];
  const q = filter.trim().toLowerCase();
  if (!root) return <Note>Carregando…</Note>;
  if (root.error) return <Note error>{root.error}</Note>;
  const row = (e, depth) => (
    <Row
      key={e.path}
      entry={e}
      depth={depth}
      expanded={expanded}
      selected={selected}
      onToggle={onToggle}
      onOpen={onOpen}
    />
  );

  const rows = [];
  const walk = (dir, depth) => {
    const list = dirs[dir];
    for (const e of list.entries) {
      rows.push(row(e, depth));
      if (e.type !== 'dir' || !expanded.has(e.path)) continue;
      const sub = dirs[e.path];
      if (!sub)
        rows.push(
          <Note key={e.path + '…'} depth={depth + 1}>
            Carregando…
          </Note>
        );
      else if (sub.error)
        rows.push(
          <Note key={e.path + '!'} depth={depth + 1} error>
            {sub.error}
          </Note>
        );
      else {
        if (!sub.entries.length)
          rows.push(
            <Note key={e.path + '∅'} depth={depth + 1}>
              Pasta vazia
            </Note>
          );
        walk(e.path, depth + 1);
      }
    }
    if (list.truncated)
      rows.push(
        <Note key={dir + '#'} depth={depth}>
          Mostrando só {list.entries.length} de {list.total} itens desta pasta.
        </Note>
      );
  };
  if (q) {
    for (const list of Object.values(dirs))
      for (const e of list.entries || []) if (e.name.toLowerCase().includes(q)) rows.push(row(e, 0));
    if (!rows.length) rows.push(<Note key="none">Nada com esse nome nas pastas abertas.</Note>);
  } else {
    walk('', 0);
    if (!root.entries.length) rows.push(<Note key="empty">A pasta do projeto está vazia.</Note>);
  }
  return (
    <div role="tree" className="ft" aria-label="Arquivos do projeto">
      {rows}
    </div>
  );
}
