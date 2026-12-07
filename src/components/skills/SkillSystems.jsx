// Skills → Sistemas: Skill Systems, skills that only work together (one origin, skills calling each other). The ones
// kept in VeSTA, the ones found among the skills the AIs already have, and the import of a whole system (a GitHub link
// read at its current commit, or a folder). A system that brings scripts asks for trust in that exact origin.
import { useEffect, useState } from 'react';
import {
  Boxes,
  Download,
  FolderOpen,
  Github,
  LoaderCircle,
  MessageSquarePlus,
  ShieldAlert,
  Trash2,
} from 'lucide-react';
import { Switch } from './SkillBits';
import { fmt } from '../../lib/skills';

const SIGNAL = {
  plugin: 'mesmo plugin',
  git: 'mesmo repositório',
  prefixo: 'nomes em família',
  citações: 'uma chama a outra',
};
const AI = { claude: 'Claude', codex: 'Codex', opencode: 'OpenCode' };
const short = (sha) => (sha ? sha.slice(0, 7) : '');

function Origin({ origin }) {
  const where = origin.kind === 'vesta' ? 'Vem com o VeSTA · ' + origin.label : origin.label || origin.path;
  return (
    <span className="system-origin">
      {where}
      {origin.commit && <span className="mono"> @{short(origin.commit)}</span>}
      {origin.license && <span> · {origin.license}</span>}
    </span>
  );
}

// What was read, before it is installed: name, the skill that starts it, its skills and the trust it needs.
function Preview({ p, busy, onInstall, onCancel }) {
  const [name, setName] = useState(p.name);
  const [entry, setEntry] = useState(p.entry);
  const [trust, setTrust] = useState(false);
  return (
    <div className="system-preview" data-system-preview>
      <div className="system-preview-head">
        <label>
          NOME
          <input value={name} maxLength={80} onChange={(e) => setName(e.target.value)} aria-label="Nome do sistema" />
        </label>
        <label>
          COMEÇA POR
          <select value={entry} onChange={(e) => setEntry(e.target.value)} aria-label="Skill de entrada">
            {p.skills.map((k) => (
              <option key={k.name} value={k.name}>
                /{k.name}
              </option>
            ))}
          </select>
        </label>
      </div>
      <p className="system-origin-line">
        <Origin origin={p.origin} /> · {p.skills.length} skills
      </p>
      <ul className="system-skill-list">
        {p.skills.map((k) => (
          <li key={k.name}>
            <b className="mono">/{k.name}</b> {k.name === entry && <span className="skill-tag solid">entrada</span>}
            {k.scripts && <span className="skill-tag warn">scripts</span>}
            <span className="skill-desc">{k.description || 'Sem descrição.'}</span>
            <small>
              ~{fmt(k.tokens)} tokens{k.files ? ' · ' + k.files + ' arquivos de apoio' : ''}
              {k.skipped ? ' · ' + k.skipped + ' deixados de fora' : ''}
            </small>
          </li>
        ))}
      </ul>
      {p.tools && (
        <label className="system-trust">
          <input type="checkbox" checked={trust} onChange={(e) => setTrust(e.target.checked)} />
          <ShieldAlert size={15} />
          <span>
            Este sistema traz scripts. O VeSTA não roda nenhum deles, mas a IA pode rodar quando o sistema estiver ativo
            num chat. Confio nesta origem{p.origin.commit ? ' (commit ' + short(p.origin.commit) + ')' : ''}.
          </span>
        </label>
      )}
      <div className="system-actions">
        <button
          className="primary-button"
          disabled={busy || !name.trim() || (p.tools && !trust)}
          onClick={() => onInstall({ scanId: p.scanId, name, entry, trust, replace: p.exists })}
        >
          <Download size={14} />
          {p.exists ? 'Atualizar sistema' : 'Instalar sistema'}
        </button>
        <button className="secondary-button" onClick={onCancel}>
          Cancelar
        </button>
      </div>
    </div>
  );
}

export function SkillSystems({ data, call, setData, notify, onUse }) {
  const systems = data.systems || [];
  const [found, setFound] = useState(null);
  const [url, setUrl] = useState('');
  const [preview, setPreview] = useState(null);
  const [busy, setBusy] = useState(false);
  const [open, setOpen] = useState(null);
  useEffect(() => {
    call('systemsFound')
      .then(setFound)
      .catch(() => setFound([]));
    // eslint-disable-next-line react-hooks/exhaustive-deps -- read once when the tab opens
  }, []);
  const run = async (fn) => {
    setBusy(true);
    try {
      return await fn();
    } catch {
      return null;
    } finally {
      setBusy(false);
    }
  };
  const scan = (args) =>
    run(async () => {
      const p = await call('systemsScan', args);
      if (p) setPreview(p);
    });
  const install = (args) =>
    run(async () => {
      const r = await call('systemsInstall', args);
      setData(r.state);
      setPreview(null);
      setUrl('');
      notify('Sistema ' + r.result.name + ' instalado');
    });
  const set = (id, patch) => run(async () => setData((await call('systemsSet', { id, ...patch })).state));
  const remove = (s) =>
    run(async () => {
      setData((await call('systemsRemove', { id: s.id })).state);
      notify('Sistema ' + s.name + ' removido');
    });
  const installedFrom = (g) => systems.some((s) => g.skills.every((k) => s.skills.some((x) => x.name === k.name)));

  return (
    <section className="skills-systems" role="tabpanel" aria-label="Sistemas">
      <p className="skills-note">
        Um sistema é um conjunto de skills que só funciona junto: vêm da mesma origem e chamam umas às outras. Ele fica
        fora da lista que vai a todo chat e só entra quando você o ativa num chat, com um objetivo.
      </p>

      {preview ? (
        <Preview p={preview} busy={busy} onInstall={install} onCancel={() => setPreview(null)} />
      ) : (
        <div className="system-import">
          <label className="skills-search">
            <Github size={15} />
            <input
              value={url}
              onChange={(e) => setUrl(e.target.value)}
              placeholder="Link do GitHub do sistema (repositório ou pasta)"
              aria-label="Link do GitHub do sistema"
              onKeyDown={(e) => e.key === 'Enter' && url.trim() && scan({ kind: 'github', url })}
            />
          </label>
          <button
            className="secondary-button"
            disabled={busy || !url.trim()}
            onClick={() => scan({ kind: 'github', url })}
          >
            {busy ? <LoaderCircle size={14} className="spin" /> : <Download size={14} />}
            Ler sistema
          </button>
          <button className="secondary-button" disabled={busy} onClick={() => scan({ kind: 'folder' })}>
            <FolderOpen size={14} />
            Escolher pasta
          </button>
        </div>
      )}

      <h3 className="systems-h">NO VESTA</h3>
      {systems.length ? (
        <div className="systems-list">
          {systems.map((s) => (
            <article key={s.id} className={'system-card' + (s.enabled ? '' : ' off')} data-system={s.id}>
              <header>
                <Boxes size={18} />
                <div>
                  <b>{s.name}</b>
                  <Origin origin={s.origin} />
                </div>
                <Switch
                  on={s.enabled}
                  label={'Ativar o sistema ' + s.name}
                  onChange={(enabled) => set(s.id, { enabled })}
                />
              </header>
              <p className="skill-desc">{s.description || 'Sem descrição.'}</p>
              <div className="system-tags">
                <span className="skill-tag">{s.skills.length} skills</span>
                <span className="skill-tag">começa por /{s.entry}</span>
                {s.tools && (
                  <span className="skill-tag warn">
                    {s.adapter ? 'programas com adaptador do VeSTA' : 'traz scripts'}
                  </span>
                )}
                {s.uses > 0 && <span className="skill-tag">{s.uses} usos</span>}
              </div>
              {open === s.id && (
                <ul className="system-skill-list">
                  {s.skills.map((k) => (
                    <li key={k.name}>
                      <b className="mono">/{k.name}</b>
                      <span className="skill-desc">{k.description || 'Sem descrição.'}</span>
                      <small>~{fmt(k.tokens)} tokens</small>
                    </li>
                  ))}
                </ul>
              )}
              <div className="system-actions">
                {onUse && (
                  <button className="primary-button" disabled={!s.enabled} onClick={() => onUse(s.id)}>
                    <MessageSquarePlus size={14} />
                    Usar num chat
                  </button>
                )}
                <button className="secondary-button" onClick={() => setOpen(open === s.id ? null : s.id)}>
                  {open === s.id ? 'Esconder skills' : 'Ver skills'}
                </button>
                <button
                  className="icon-button"
                  title="Remover"
                  aria-label={'Remover o sistema ' + s.name}
                  onClick={() => remove(s)}
                >
                  <Trash2 size={14} />
                </button>
              </div>
            </article>
          ))}
        </div>
      ) : (
        <div className="skills-empty">
          Nenhum sistema ainda. Leia um link do GitHub ou traga um encontrado nas suas IAs.
        </div>
      )}

      <h3 className="systems-h">ENCONTRADOS NAS SUAS IAS</h3>
      {!found ? (
        <div className="skills-empty">
          <LoaderCircle size={16} className="spin" /> Procurando…
        </div>
      ) : found.length ? (
        <div className="systems-found">
          {found.map((g) => (
            <div key={g.key} className="skill-native-row" data-found={g.name}>
              <div>
                <span className="skill-name">{g.name}</span>
                {g.signals.map((x) => (
                  <span key={x} className="skill-tag">
                    {SIGNAL[x] || x}
                  </span>
                ))}
                <div className="skill-desc">
                  {g.skills.length} skills: {g.skills.map((k) => '/' + k.name).join(', ')}
                </div>
                <div className="skill-where">
                  {g.providers.map((p) => AI[p] || p).join(' e ')} · {g.label}
                </div>
              </div>
              <button
                className="secondary-button"
                disabled={busy || installedFrom(g)}
                onClick={() => scan({ kind: 'found', key: g.key })}
              >
                <Download size={14} />
                {installedFrom(g) ? 'Já está no VeSTA' : 'Trazer como sistema'}
              </button>
            </div>
          ))}
        </div>
      ) : (
        <div className="skills-empty">Nenhum conjunto de skills encontrado nas suas IAs.</div>
      )}
    </section>
  );
}
