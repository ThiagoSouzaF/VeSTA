import { useCallback, useEffect, useState } from 'react';

export const FILES_EVENT = 'vesta:toggle-files';
export const FILES_MIN = 320;
export const FILES_MAX = 900;
const OPEN_KEY = 'vesta.files.open';
const WIDTH_KEY = 'vesta.files.width';

export const clampWidth = (w) => Math.min(FILES_MAX, Math.max(FILES_MIN, Math.round(Number(w)) || 560));
const read = (key) => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};
const write = (key, value) => {
  try {
    localStorage.setItem(key, String(value));
  } catch {}
};

// Open/closed state and width of the project files panel; both are remembered. Ctrl+Shift+E reaches it as a window event.
export function useFilesPanel(enabled) {
  const [open, setOpen] = useState(() => read(OPEN_KEY) === '1');
  const [width, setWidthState] = useState(() => clampWidth(read(WIDTH_KEY) || 560));
  const toggle = useCallback(
    () =>
      setOpen((o) => {
        write(OPEN_KEY, o ? '0' : '1');
        return !o;
      }),
    []
  );
  useEffect(() => {
    if (!enabled) return;
    window.addEventListener(FILES_EVENT, toggle);
    return () => window.removeEventListener(FILES_EVENT, toggle);
  }, [enabled, toggle]);
  const setWidth = useCallback((w, save = true) => {
    const v = clampWidth(w);
    setWidthState(v);
    if (save) write(WIDTH_KEY, v);
  }, []);
  return { open, toggle, width, setWidth };
}
