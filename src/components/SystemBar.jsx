// A Skill System in a common chat: the composer's picker (which system, with what budget) and the bar above the
// composer while it is on (the stage the AI says it is in, the budget spent, stop and turn off). The budget rules
// live in electron/shared/systems.cjs, shared with the main process.
import { useState } from 'react';
import { Boxes, ChevronDown, Square, Power, RotateCcw } from 'lucide-react';
import shared from '../../electron/shared/systems.cjs';

const { DEFAULT_BUDGET, stageOf, OVER_TEXT } = shared;
const short = (n) => (n >= 1e6 ? +(n / 1e6).toFixed(1) + ' mi' : n >= 1e3 ? Math.round(n / 1e3) + ' mil' : String(n));

export function SystemPicker({ chat, systems = [], disabled, call, setData, notify }) {
  const [open, setOpen] = useState(false);
  const [pick, setPick] = useState(null);
  const [minutes, setMinutes] = useState(DEFAULT_BUDGET.minutes);
  const [thousands, setThousands] = useState(DEFAULT_BUDGET.tokens / 1000);
  const usable = systems.filter((s) => s.enabled);
  if (!chat || (!usable.length && !chat.system)) return null;
  const use = async (id) => {
    setOpen(false);
    setPick(null);
    try {
      const r = await call('systemsUse', { chatId: chat.id, id, budget: { minutes, tokens: thousands * 1000 } });
      setData(r.state);
      notify(id ? 'Sistema ' + usable.find((s) => s.id === id).name + ' ativo nesta conversa' : 'Sistema desligado');
    } catch {}
  };
  return (
    <span
      className="mode-picker system-picker"
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) setOpen(false);
      }}
    >
      <button
        type="button"
        className={'mode-chip' + (chat.system ? ' system-on' : '')}
        disabled={disabled}
        title="Usar um Skill System nesta conversa"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <Boxes size={11} />
        {chat.system ? chat.system.name : 'Sistema'}
        <ChevronDown size={10} />
      </button>
      {open && (
        <div className="mode-menu system-menu" role="menu">
          {usable.map((s) => (
            <button
              type="button"
              role="menuitemradio"
              aria-checked={chat.system?.id === s.id}
              className={pick === s.id || chat.system?.id === s.id ? 'chosen' : ''}
              key={s.id}
              onClick={() => setPick(s.id)}
            >
              <Boxes size={14} />
              <div>
                <strong>{s.name}</strong>
                <span>
                  {s.skills.length} skills · começa por /{s.entry}
                </span>
              </div>
            </button>
          ))}
          {pick && (
            <div className="system-budget" data-system-budget>
              <label>
                Minutos
                <input
                  type="number"
                  min="0"
                  max="1440"
                  value={minutes}
                  aria-label="Minutos de orçamento"
                  onChange={(e) => setMinutes(Number(e.target.value))}
                />
              </label>
              <label>
                Mil tokens
                <input
                  type="number"
                  min="0"
                  max="100000"
                  value={thousands}
                  aria-label="Mil tokens de orçamento"
                  onChange={(e) => setThousands(Number(e.target.value))}
                />
              </label>
              <small>0 = sem limite. Tokens novos, sem contar cache.</small>
              <button type="button" className="primary-button" onClick={() => use(pick)}>
                Ativar
              </button>
            </div>
          )}
          {chat.system && (
            <button type="button" role="menuitem" onClick={() => use(null)}>
              <Power size={14} />
              <div>
                <strong>Desligar o sistema</strong>
                <span>A conversa segue normal</span>
              </div>
            </button>
          )}
        </div>
      )}
    </span>
  );
}

export function SystemBar({ chat, running, call, setData }) {
  const sys = chat?.system;
  if (!sys) return null;
  const last = [...(chat.messages || [])].reverse().find((m) => m.role === 'assistant' && stageOf(m.text));
  const stage = last ? stageOf(last.text) : '';
  const mins = sys.startedAt ? Math.floor((Date.now() - sys.startedAt) / 60000) : 0;
  const { minutes, tokens } = sys.budget || {};
  const off = () => call('systemsUse', { chatId: chat.id }).then((r) => setData(r.state));
  const again = () =>
    call('systemsUse', { chatId: chat.id, id: sys.id, budget: sys.budget }).then((r) => setData(r.state));
  return (
    <div className={'system-bar' + (sys.over ? ' over' : '')} data-system-bar role="status">
      <Boxes size={14} />
      <b>{sys.name}</b>
      <span className="system-stage">
        {stage ? 'Etapa: ' + stage : running ? 'Começando…' : 'Aguardando o objetivo'}
      </span>
      <span className="system-spent">
        {minutes ? mins + ' de ' + minutes + ' min' : mins + ' min'} ·{' '}
        {tokens ? short(sys.tokens || 0) + ' de ' + short(tokens) + ' tokens' : short(sys.tokens || 0) + ' tokens'}
      </span>
      {sys.over && <span className="system-over">{OVER_TEXT[sys.over]}</span>}
      <span className="system-bar-actions">
        {running && (
          <button type="button" className="secondary-button" onClick={() => call('stop', { chatId: chat.id })}>
            <Square size={12} fill="currentColor" />
            Parar
          </button>
        )}
        {sys.over && !running && (
          <button type="button" className="secondary-button" onClick={again}>
            <RotateCcw size={12} />
            Novo orçamento
          </button>
        )}
        <button type="button" className="secondary-button" disabled={running} onClick={off}>
          <Power size={12} />
          Desligar
        </button>
      </span>
    </div>
  );
}
