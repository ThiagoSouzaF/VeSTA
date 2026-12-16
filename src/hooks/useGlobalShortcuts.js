import { useEffect, useRef } from 'react';
import { FILES_EVENT } from './useFilesPanel';

// Ctrl/Cmd+N new chat, Ctrl/Cmd+K focus the search (opening Conversas), Ctrl/Cmd+B opens or closes Conversas, Esc closes
// the modal, Ctrl/Cmd+Shift+E toggles the project files panel. The handlers are read through a ref, so the
// window listener is added once and always calls the latest ones.
export function useGlobalShortcuts({ openNew, closeModal, toggleDrawer }) {
  const latest = useRef({ openNew, closeModal, toggleDrawer });
  latest.current = { openNew, closeModal, toggleDrawer };
  useEffect(() => {
    const listener = (e) => {
      // Ctrl/Cmd+Shift+E: project files panel (the chat page listens).
      if ((e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && e.key.toLowerCase() === 'e') {
        e.preventDefault();
        window.dispatchEvent(new Event(FILES_EVENT));
      }
      if ((e.ctrlKey || e.metaKey) && e.key === 'n') {
        e.preventDefault();
        latest.current.openNew();
      }
      if ((e.ctrlKey || e.metaKey) && e.key === 'k') {
        e.preventDefault();
        latest.current.toggleDrawer?.(true);
        setTimeout(() => document.getElementById('search-chats')?.focus(), 0);
      }
      if ((e.ctrlKey || e.metaKey) && e.key === 'b') {
        e.preventDefault();
        latest.current.toggleDrawer?.();
      }
      if (e.key === 'Escape') latest.current.closeModal();
    };
    window.addEventListener('keydown', listener);
    return () => window.removeEventListener('keydown', listener);
  }, []);
}
