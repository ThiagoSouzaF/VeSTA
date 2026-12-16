import { useEffect, useRef, useState } from 'react';
import { ChevronUp, LoaderCircle, Mic, Square, SquareTerminal } from 'lucide-react';
import { useVoiceRecorder } from '../hooks/useVoiceRecorder';
import { formatTime, getVoiceLang, insertAtCursor, MAX_SECONDS, micError, nativeVoice } from '../lib/voice';
import { VoiceInstall } from './VoiceInstall';

// Microphone of the composer: click records, click again transcribes locally and puts the text at the cursor (never
// sends it). Esc cancels. Without the engine installed the first click offers the download instead of recording.
// For Claude and Codex with a chat, a small menu opens their own voice mode in the terminal.
export function VoiceButton({ call, notify, chat, provider, textarea, input, setDraft, draftKey, disabled }) {
  const [phase, setPhase] = useState('idle'); // idle | transcribing | error
  const [panel, setPanel] = useState(null); // null | invite | menu
  const [status, setStatus] = useState(null);
  const [error, setError] = useState('');
  const latest = useRef({ input, draftKey });
  latest.current = { input, draftKey };
  const wrap = useRef(null);
  const native = chat ? nativeVoice(provider) : null;

  const rec = useVoiceRecorder({ onLimit: () => finish() });
  const state = rec.recording ? 'recording' : phase;

  const fail = (message) => {
    setError(message);
    setPhase('error');
    notify(message);
  };

  async function begin() {
    setError('');
    setPhase('idle');
    let s = status;
    try {
      s = await call('voiceStatus');
      setStatus(s);
    } catch {
      return;
    }
    if (!s.installed) return setPanel('invite');
    try {
      await rec.start();
    } catch (e) {
      fail(micError(e));
    }
  }

  async function finish() {
    const wav = rec.stop();
    if (!wav) return;
    const el = textarea.current;
    const at = {
      start: el?.selectionStart ?? latest.current.input.length,
      end: el?.selectionEnd ?? latest.current.input.length,
    };
    setPhase('transcribing');
    try {
      const { text } = await call('voiceTranscribe', { wav, lang: getVoiceLang() });
      if (!text) {
        setPhase('idle');
        return notify('Não ouvi nenhuma fala. Tente de novo, mais perto do microfone.');
      }
      const next = insertAtCursor(latest.current.input, text, at.start, at.end);
      setDraft(latest.current.draftKey, next.text);
      setPhase('idle');
      requestAnimationFrame(() => {
        textarea.current?.focus();
        textarea.current?.setSelectionRange(next.caret, next.caret);
      });
    } catch (e) {
      // `call` already told the person; the button keeps a short reason.
      setError(e.message || 'Falha na transcrição.');
      setPhase('error');
    }
  }

  // Esc cancels the recording; a click outside closes the panel.
  useEffect(() => {
    if (!rec.recording) return;
    const onKey = (e) => {
      if (e.key !== 'Escape') return;
      e.preventDefault();
      e.stopPropagation();
      rec.cancel();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [rec.recording]);
  useEffect(() => {
    if (!panel) return;
    const onDown = (e) => !wrap.current?.contains(e.target) && setPanel(null);
    document.addEventListener('mousedown', onDown);
    return () => document.removeEventListener('mousedown', onDown);
  }, [panel]);

  const label = {
    idle: 'Gravar voz',
    recording: 'Parar e transcrever',
    transcribing: 'Transcrevendo…',
    error: 'Tentar gravar de novo',
  }[state];
  const bars = [0.35, 0.7, 1, 0.7, 0.35].map((k) => Math.max(0.12, Math.min(1, rec.meter * k * 1.6)));

  return (
    <span className="voice" ref={wrap} data-voice-state={state}>
      <button
        type="button"
        className={'attach-button voice-button ' + state}
        aria-label={label}
        title={label + (state === 'idle' ? ' (a transcrição roda no seu PC)' : '')}
        disabled={disabled || state === 'transcribing'}
        onClick={() => (state === 'recording' ? finish() : begin())}
      >
        {state === 'recording' ? (
          <Square size={12} fill="currentColor" />
        ) : state === 'transcribing' ? (
          <LoaderCircle size={15} className="spin" />
        ) : (
          <Mic size={15} />
        )}
      </button>
      {native && state === 'idle' && (
        <button
          type="button"
          className="attach-button voice-more"
          aria-label="Mais opções de voz"
          aria-expanded={panel === 'menu'}
          disabled={disabled}
          onClick={() => setPanel(panel === 'menu' ? null : 'menu')}
        >
          <ChevronUp size={12} />
        </button>
      )}
      {state === 'recording' && (
        <span className="voice-live" role="status">
          <span className="voice-meter" aria-hidden="true">
            {bars.map((h, i) => (
              <i key={i} style={{ height: Math.round(h * 14) + 'px' }} />
            ))}
          </span>
          {formatTime(rec.seconds)} / {formatTime(MAX_SECONDS)} · Esc cancela
        </span>
      )}
      {state === 'transcribing' && <span className="voice-live">Transcrevendo…</span>}
      {state === 'error' && <span className="voice-live voice-error">{error}</span>}
      {panel === 'invite' && status && (
        <div className="voice-pop" role="dialog" aria-label="Ditar com a sua voz">
          <strong>Ditar com a sua voz</strong>
          <p>
            A transcrição roda no seu PC (whisper.cpp), sem enviar o áudio a ninguém. Para isso o VeSTA baixa o motor
            (~9 MB, do GitHub) e um modelo (do Hugging Face), conferidos por SHA-256.
          </p>
          <VoiceInstall
            call={call}
            status={status}
            onDone={(s) => {
              setStatus(s);
              setPanel(null);
              notify('Voz instalada. Clique no microfone para ditar.');
            }}
          />
        </div>
      )}
      {panel === 'menu' && native && (
        <div className="voice-pop voice-menu" role="menu">
          <button
            type="button"
            role="menuitem"
            data-action="voice-native"
            onClick={async () => {
              setPanel(null);
              try {
                await call('openTerminal', { chatId: chat.id });
                notify(native.notice);
              } catch {}
            }}
          >
            <SquareTerminal size={14} />
            Voz nativa no terminal
          </button>
        </div>
      )}
    </span>
  );
}
