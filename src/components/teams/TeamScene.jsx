// The desk as a free scene (visual v3): the scene is a document of its own in a sandboxed frame (opaque origin, no
// network: see electron/teams/scenes.cjs) that draws and animates the whole room; VeSTA only talks to it by
// postMessage and draws on top, in the 1600x900 space the scene reports: a tag per member (name, state, buttons) at
// its `seat`, the wires between `anchors` and the packets of the team's real messages.
//   VeSTA -> scene: init (members, reducedMotion), state (per member, on each change), message / arrive (a packet
//   leaves / reaches), pause / resume (window hidden, desk out of view).
//   scene -> VeSTA: ready { seats, anchors }, anchors (characters moved). Checked by createSceneBridge (lib/teamScene).
// No ready in READY_TIMEOUT_MS, or the frame leaving the scene -> onFail (the classic desk with a notice).
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { MessageSquare } from 'lucide-react';
import { ProviderIcon } from '../ProviderIcon';
import { useWireMessages } from './useWireMessages';
import { HUMAN, KIND_LABELS, STATE_LABELS, memberState, openAsks, wireKey, wiresOf } from '../../lib/teams';
import {
  READY_TIMEOUT_MS,
  STAGE_W,
  TALK_MS,
  changedStates,
  createSceneBridge,
  sceneCurve,
  sceneKind,
  sceneMembers,
  sceneStates,
} from '../../lib/teamScene';

const SCENE_LABELS = { idle: 'parado', working: 'trabalhando', talking: 'falando', waiting: 'esperando' };
const reducedMotion = () => !!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

export function TeamScene({ team, places = [], focus, onFocus, onTalk, ahead, onMerge, scene, onFail }) {
  const frame = useRef(null);
  const box = useRef(null);
  const svg = useRef(null);
  const wires = useRef({});
  const tags = useRef({});
  // { key, seats, anchors } of the load that said ready (a layout of an older load is no layout).
  const [ready, setReady] = useState(null);
  const [size, setSize] = useState({ w: 0, h: 0 });
  const [talk, setTalk] = useState({});
  const timers = useRef({});
  const cast = sceneMembers(team);
  const ids = cast.map((m) => m.id);
  // A new scene or a new cast loads the frame again (init goes once per load).
  const castKey = cast.map((m) => [m.id, m.name, m.role, m.lead ? 1 : 0].join(':')).join('|');
  const loadKey = scene.key + '|' + castKey;
  const layout = ready?.key === loadKey ? ready : null;
  const post = (msg) => frame.current?.contentWindow?.postMessage(msg, '*');

  useLayoutEffect(() => {
    const el = box.current;
    const measure = () => setSize({ w: el.clientWidth, h: el.clientHeight });
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // ---- the bridge: init on load, ready within the time limit, anchors when the characters move ------------------
  const sent = useRef({});
  const paused = useRef(false);
  useEffect(() => {
    const bridge = createSceneBridge({ ids, frameWindow: () => frame.current?.contentWindow });
    let answered = false;
    const timer = setTimeout(() => !answered && onFail(), READY_TIMEOUT_MS);
    const listen = (e) => {
      const msg = bridge(e);
      if (!msg) return;
      if (msg.type === 'ready') {
        answered = true;
        clearTimeout(timer);
        sent.current = {};
        paused.current = false;
        setReady({ key: loadKey, seats: msg.seats, anchors: msg.anchors });
      } else setReady((l) => (l?.key === loadKey ? { ...l, anchors: msg.anchors } : l));
    };
    window.addEventListener('message', listen);
    return () => {
      clearTimeout(timer);
      window.removeEventListener('message', listen);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- per load
  }, [loadKey]);
  // The frame loads once per scene: a second load means the scene went somewhere else (a navigation the CSP blocked
  // leaves an error page): back to the classic desk.
  const loads = useRef({ key: null, n: 0 });
  const onLoad = () => {
    if (loads.current.key !== loadKey) loads.current = { key: loadKey, n: 0 };
    if (++loads.current.n > 1) return onFail();
    post({ type: 'init', members: cast.map((m) => ({ ...m })), reducedMotion: reducedMotion() });
  };
  useEffect(() => () => Object.values(timers.current).forEach(clearTimeout), []);

  // ---- states: one `state` per change of each member, once the scene is ready -------------------------------------
  const asks = openAsks(team);
  const states = sceneStates(team, { memberState, asks: asks.length, talking: talk });
  useEffect(() => {
    if (!layout) return;
    for (const [id, state] of changedStates(sent.current, states)) post({ type: 'state', id, state });
    sent.current = states;
  });

  // ---- pause / resume: the window hidden or the desk out of view --------------------------------------------------
  useEffect(() => {
    if (!layout) return;
    let inView = true;
    const sync = () => {
      const p = document.hidden || !inView;
      if (p !== paused.current) post({ type: (paused.current = p) ? 'pause' : 'resume' });
    };
    const io = new IntersectionObserver((entries) => {
      inView = entries.some((e) => e.isIntersecting);
      sync();
    });
    io.observe(box.current);
    document.addEventListener('visibilitychange', sync);
    sync();
    return () => {
      io.disconnect();
      document.removeEventListener('visibilitychange', sync);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- per ready scene
  }, [!!layout, loadKey]);

  // ---- messages: the packet on the overlay, message / arrive to the scene -----------------------------------------
  function speak(id) {
    setTalk((t) => ({ ...t, [id]: true }));
    clearTimeout(timers.current[id]);
    timers.current[id] = setTimeout(() => setTalk((t) => ({ ...t, [id]: false })), TALK_MS);
  }
  const say = (type, msg) => post({ type, from: msg.from, to: msg.to, kind: sceneKind(msg.kind) });
  function arrive(msg) {
    say('arrive', msg);
    speak(msg.to);
    const b = tags.current[msg.to]?.querySelector('.team-bubble');
    if (!b) return;
    b.querySelector('small').textContent = KIND_LABELS[msg.kind] || '';
    b.querySelector('span').textContent = msg.text.length > 90 ? msg.text.slice(0, 88) + '…' : msg.text;
    b.classList.add('on');
    clearTimeout(b.timer);
    b.timer = setTimeout(() => b.classList.remove('on'), 3200);
  }
  useWireMessages({
    messages: team.messages,
    svg,
    wires,
    ready: !!layout && size.w > 0,
    onLeave: (msg) => {
      say('message', msg);
      speak(msg.from);
    },
    onArrive: arrive,
  });

  // ---- drawing on top -----------------------------------------------------------------------------------------------
  const k = size.w / STAGE_W;
  const pairs = wiresOf(team);
  const near = (id) =>
    !focus || id === focus || pairs.some(([a, b]) => (a === focus && b === id) || (b === focus && a === id));
  const at = (id) => layout.anchors[id].map((n) => n * k);
  const pick = (id) => onFocus(focus === id ? null : id);
  const keys = (id) => (e) => e.key === 'Enter' && pick(id);
  const stop = (e) => e.stopPropagation();

  return (
    <section
      className="team-stage scene"
      data-art="scene"
      data-scene-ready={layout ? 'yes' : 'no'}
      aria-label="Mesa da equipe"
    >
      <div className="team-scene" ref={box}>
        <iframe
          key={loadKey}
          ref={frame}
          className="team-scene-frame"
          data-scene={scene.preset || 'team'}
          title={'Cena da equipe: ' + scene.name}
          src={scene.url}
          sandbox="allow-scripts"
          referrerPolicy="no-referrer"
          allow=""
          tabIndex={-1}
          onLoad={onLoad}
          onError={onFail}
        />
        <svg className="team-wires" ref={svg} aria-hidden="true">
          {layout &&
            size.w > 0 &&
            pairs
              .filter(([a, b]) => layout.anchors[a] && layout.anchors[b])
              .map(([a, b]) => {
                const key = wireKey(a, b);
                const d = sceneCurve(at(a), at(b), k);
                return (
                  <g
                    key={key}
                    data-wire={key}
                    className={'team-wire' + (focus && a !== focus && b !== focus ? ' dim' : '')}
                    ref={(g) => {
                      if (!g) return; // kept: a re-render must not lose a wire that is carrying a message
                      const w = (wires.current[key] ||= {});
                      Object.assign(w, { g, a, base: g.querySelector('.base'), tag: null });
                    }}
                  >
                    <path className="glow" d={d} />
                    <path className="base" d={d} />
                  </g>
                );
              })}
        </svg>
        {layout &&
          cast.map((c) => {
            const seat = layout.seats[c.id];
            const m = team.members.find((x) => x.id === c.id);
            const you = c.id === HUMAN;
            const n = ahead?.[c.id] || 0;
            const vps =
              m?.place && m.place !== 'pc' ? places.find((p) => p.id === m.place) || { name: 'lugar esquecido' } : null;
            const label = you
              ? asks.length
                ? 'esperando você' + (asks.length > 1 ? ' (' + asks.length + ')' : '')
                : SCENE_LABELS[states[c.id]]
              : SCENE_LABELS[states[c.id]];
            return (
              <div
                key={c.id}
                className={
                  'team-scene-tag' + (you ? ' you' : '') + (focus === c.id ? ' sel' : '') + (near(c.id) ? '' : ' dim')
                }
                data-agent={c.id}
                data-state={states[c.id]}
                tabIndex={0}
                role="button"
                aria-label={
                  c.name + ', ' + (you ? 'você' : c.role) + ', ' + (m ? STATE_LABELS[memberState(team, m)] : label)
                }
                ref={(el) => (tags.current[c.id] = el)}
                style={{ left: (seat.x / 16).toFixed(3) + '%', top: (seat.y / 9).toFixed(3) + '%' }}
                onClick={() => pick(c.id)}
                onKeyDown={keys(c.id)}
              >
                <div className="team-bubble" aria-hidden="true">
                  <small />
                  <span />
                </div>
                <div className="team-scene-name">
                  <i className="dot" />
                  <b>{c.name}</b>
                  {c.lead && <small>líder</small>}
                  <span className="team-scene-state">{label}</span>
                </div>
                {/* Compact over the art: the rest shows on hover, focus or when the member is picked. */}
                <div className="team-scene-more">
                  {m && <ProviderIcon id={m.provider} small />}
                  <span className="team-scene-role">{you ? 'aprova e decide' : c.role}</span>
                  {m && (
                    <button
                      className="team-card-open"
                      title={'Conversar com ' + c.name}
                      aria-label={'Conversar com ' + c.name}
                      onClick={(e) => {
                        stop(e);
                        onTalk(c.id);
                      }}
                    >
                      <MessageSquare size={12} />
                    </button>
                  )}
                </div>
                {vps && (
                  <span className={'team-place' + (vps.online === false ? ' off' : '')} data-place={m.place}>
                    {vps.online === false ? '✕ ' : ''}
                    {vps.name}
                  </span>
                )}
                {you && asks.length > 0 && (
                  <button
                    className="ink"
                    data-action="see-waiting"
                    onClick={(e) => {
                      stop(e);
                      onTalk(HUMAN);
                    }}
                  >
                    Ver e responder{asks.length > 1 ? ' (' + asks.length + ')' : ''}
                  </button>
                )}
                {n > 0 && (
                  <button
                    className="team-merge"
                    onClick={(e) => {
                      stop(e);
                      onMerge(m);
                    }}
                    title={'Juntar ' + m.branch + ' no projeto'}
                  >
                    Juntar {n} commit{n === 1 ? '' : 's'}
                  </button>
                )}
              </div>
            );
          })}
      </div>
    </section>
  );
}
