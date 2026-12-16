import { useCallback, useEffect, useRef, useState } from 'react';
import { filesCall } from './filesApi';

// Folders of the project tree, loaded on demand: `dirs` maps a folder path ('' is the root) to its listing.
export function useTree(chatId, enabled) {
  const [dirs, setDirs] = useState({});
  const [expanded, setExpanded] = useState(() => new Set());
  const latest = useRef({ dirs, expanded, chatId });
  latest.current = { dirs, expanded, chatId };

  const load = useCallback(async (dir) => {
    const id = latest.current.chatId;
    try {
      const r = await filesCall('filesList', { chatId: id, dir });
      if (latest.current.chatId === id) setDirs((d) => ({ ...d, [dir]: r }));
    } catch (e) {
      if (latest.current.chatId === id) setDirs((d) => ({ ...d, [dir]: { entries: [], error: e.message } }));
    }
  }, []);

  // A new conversation starts from its own root.
  useEffect(() => {
    setDirs({});
    setExpanded(new Set());
    if (enabled) load('');
  }, [chatId, enabled, load]);

  const toggle = useCallback(
    (dir) => {
      const open = latest.current.expanded.has(dir);
      setExpanded((s) => {
        const n = new Set(s);
        if (open) n.delete(dir);
        else n.add(dir);
        return n;
      });
      if (!open && !latest.current.dirs[dir]) load(dir);
    },
    [load]
  );

  // After the AI worked: list again the root and every folder that is open.
  const reload = useCallback(async () => {
    await Promise.all(['', ...latest.current.expanded].map((d) => load(d)));
  }, [load]);

  return { dirs, expanded, toggle, reload };
}
