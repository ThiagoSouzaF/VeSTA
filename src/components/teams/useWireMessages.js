// Every real message of the team running along its wire, shared by the classic desk and the scene (TeamScene). The
// animation is imperative (refs, requestAnimationFrame): a re-render never restarts a message.
//   wires.current[wireKey(a, b)] = { g, a, base, tag }: the <g> of the wire, its first end, its path and its label.
//   onLeave(msg): a packet starts (or would, when there is no wire). onArrive(msg): it reached `msg.to`.
import { useEffect, useRef } from 'react';
import { KIND_LABELS, travels, wireKey } from '../../lib/teams';

const NS = 'http://www.w3.org/2000/svg';
const DUR = 1500;
// After a pause (the screen was closed, the window hidden) only the last ones travel, not a backlog.
const MAX_BURST = 6;
const reduced = () => window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

function svgEl(tag, attrs, parent) {
  const e = document.createElementNS(NS, tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  parent?.appendChild(e);
  return e;
}
// The shape says the kind: task square, question/answer circle, review diamond, the person's yes a star.
function shape(kind, g) {
  if (kind === 'task') return svgEl('rect', { class: 'core', x: -5.5, y: -5.5, width: 11, height: 11 }, g);
  if (kind === 'review') return svgEl('polygon', { class: 'core', points: '0,-7.5 7.5,0 0,7.5 -7.5,0' }, g);
  if (kind === 'human')
    return svgEl(
      'polygon',
      { class: 'core', points: '0,-8 2.3,-3 7.6,-2.5 3.6,1.2 4.7,6.5 0,3.8 -4.7,6.5 -3.6,1.2 -7.6,-2.5 -2.3,-3' },
      g
    );
  return svgEl('circle', { class: 'core', r: 5.5 }, g);
}

function heat(w, from) {
  w.live = (w.live || 0) + 1;
  w.g.classList.add('hot');
  w.g.classList.toggle('rev', w.a !== from);
}
function cool(w) {
  w.live = Math.max(0, w.live - 1);
  const stamp = (w.cooling = Symbol());
  setTimeout(() => {
    if (w.cooling === stamp && !w.live) {
      w.g.classList.remove('hot', 'rev');
      if (w.tag) w.tag.textContent = '';
    }
  }, 1800);
}

// One message along its wire (read on every frame: moving an end mid-way takes the message along).
function travel(msg, { svg, wires, onLeave, onArrive }) {
  onLeave(msg);
  const w = wires.current[wireKey(msg.from, msg.to)];
  if (!w?.base?.isConnected || !svg.current) return onArrive(msg);
  heat(w, msg.from);
  if (w.tag) w.tag.textContent = msg.kind === 'ask' || msg.kind === 'answer' ? 'conversando' : KIND_LABELS[msg.kind];
  const back = w.a !== msg.from;
  // Hidden until the first frame puts it on the wire (else it flashes in the corner of the desk).
  const g = svgEl('g', { class: 'team-packet', visibility: 'hidden', 'data-kind': msg.kind }, svg.current);
  const trail = [0, 1, 2, 3, 4, 5].map((i) =>
    svgEl('circle', { class: 'trail', r: 3.6 - i * 0.5, opacity: 0.55 - i * 0.09 }, g)
  );
  const halo = svgEl('circle', { class: 'halo', r: 11 }, g);
  const core = shape(msg.kind, g);
  const start = performance.now();
  const at = (d) => {
    const len = w.base.getTotalLength();
    return w.base.getPointAtLength(Math.min(len, Math.max(0, back ? len * (1 - d) : len * d)));
  };
  const frame = (t) => {
    const e = reduced() ? 1 : Math.min(1, (t - start) / DUR);
    const ease = e < 0.5 ? 2 * e * e : 1 - Math.pow(-2 * e + 2, 2) / 2;
    const pt = at(ease);
    core.setAttribute('transform', 'translate(' + pt.x + ',' + pt.y + ')');
    halo.setAttribute('cx', pt.x);
    halo.setAttribute('cy', pt.y);
    halo.setAttribute('r', 9 + Math.sin(t / 90) * 2.5);
    trail.forEach((c, i) => {
      const q = at(Math.max(0, ease - (i + 1) * 0.028));
      c.setAttribute('cx', q.x);
      c.setAttribute('cy', q.y);
    });
    g.removeAttribute('visibility');
    if (e < 1 && g.isConnected) return requestAnimationFrame(frame);
    g.remove();
    cool(w);
    onArrive(msg);
  };
  requestAnimationFrame(frame);
}

// New messages since the desk opened travel; the ones already there do not. `ready`: the wires are drawn.
export function useWireMessages({ messages, svg, wires, ready, onLeave, onArrive }) {
  const seen = useRef(null);
  useEffect(() => {
    const msgs = messages || [];
    if (!seen.current) {
      seen.current = new Set(msgs.map((m) => m.id));
      return;
    }
    if (!ready) return;
    const fresh = msgs.filter((m) => !seen.current.has(m.id));
    for (const m of fresh) seen.current.add(m.id);
    fresh
      .filter(travels)
      .slice(-MAX_BURST)
      .forEach((m, i) => setTimeout(() => travel(m, { svg, wires, onLeave, onArrive }), i * 350));
    // eslint-disable-next-line react-hooks/exhaustive-deps -- runs per batch of messages
  }, [messages, ready]);
}
