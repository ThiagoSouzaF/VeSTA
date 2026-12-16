import { useCallback, useEffect, useRef, useState } from 'react';
import { filesCall } from './filesApi';

// The file open in the panel: its disk version, the draft being edited, and what to do when the disk changed under it.
export function useOpenFile(chatId) {
  const [path, setPath] = useState(null);
  const [file, setFile] = useState(null); // { text, mtime, size, eol, bom, encoding }
  const [draft, setDraft] = useState('');
  const [editing, setEditing] = useState(false);
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [stale, setStale] = useState(null); // mtime found on disk when it differs from the one we read
  const dirty = !!file && draft !== file.text;
  const latest = useRef({});
  latest.current = { chatId, path, file, draft, dirty, stale };

  useEffect(() => {
    setPath(null);
    setFile(null);
    setDraft('');
    setEditing(false);
    setError('');
    setStale(null);
  }, [chatId]);

  const read = useCallback(async (p) => {
    const id = latest.current.chatId;
    const r = await filesCall('fileRead', { chatId: id, path: p });
    return latest.current.chatId === id ? r : null;
  }, []);

  const open = useCallback(
    async (p) => {
      if (latest.current.dirty && !window.confirm('Descartar as alterações não salvas deste arquivo?')) return;
      latest.current.path = p;
      setPath(p);
      setFile(null);
      setDraft('');
      setEditing(false);
      setStale(null);
      setError('');
      setLoading(true);
      try {
        const r = await read(p);
        if (r && latest.current.path === p) {
          setFile(r);
          setDraft(r.text);
        }
      } catch (e) {
        if (latest.current.path === p) setError(e.message);
      } finally {
        if (latest.current.path === p) setLoading(false);
      }
    },
    [read]
  );

  const save = useCallback(async ({ force = false } = {}) => {
    const { path: p, file: f, draft: d, stale: s } = latest.current;
    if (!p || !f) return;
    setSaving(true);
    setError('');
    try {
      const r = await filesCall('fileWrite', {
        chatId: latest.current.chatId,
        path: p,
        text: d,
        mtime: force ? s : f.mtime,
      });
      if (r.conflict) setStale(r.mtime);
      else {
        setFile({ ...f, text: d, mtime: r.mtime, size: r.size });
        setStale(null);
      }
    } catch (e) {
      setError(e.message);
    } finally {
      setSaving(false);
    }
  }, []);

  const discard = useCallback(() => {
    setDraft(latest.current.file?.text ?? '');
    setEditing(false);
    setStale(null);
  }, []);

  // Loads the disk version again, dropping the draft (after "Recarregar").
  const reload = useCallback(async () => {
    const p = latest.current.path;
    if (!p) return;
    try {
      const r = await read(p);
      if (r && latest.current.path === p) {
        setFile(r);
        setDraft(r.text);
        setStale(null);
        setError('');
      }
    } catch (e) {
      setError(e.message);
    }
  }, [read]);

  // After the AI worked: an unedited file takes the new disk version; one with changes only warns.
  const refresh = useCallback(async () => {
    const { path: p, file: f, dirty: changed } = latest.current;
    if (!p || !f) return;
    try {
      const r = await read(p);
      if (!r || latest.current.path !== p || r.mtime === f.mtime) return;
      if (changed) setStale(r.mtime);
      else {
        setFile(r);
        setDraft(r.text);
      }
    } catch (e) {
      if (latest.current.path === p) setError(e.message);
    }
  }, [read]);

  return {
    path,
    file,
    draft,
    setDraft,
    editing,
    setEditing,
    dirty,
    error,
    loading,
    saving,
    stale,
    open,
    save,
    discard,
    reload,
    refresh,
  };
}
