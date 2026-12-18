// The offscreen renderer of the scene generation (teams/scene-gen.cjs): runs a draft scene the way the desk does and
// measures it, inside the packaged app (no Playwright).
//   - An invisible window (show: false, offscreen rendering, sandbox, context isolation, no node, no preload) in a
//     session of its own, in memory, where every request that is not vesta-scene:, data: or blob: is cancelled, every
//     permission and download refused.
//   - In that session vesta-scene://host/<token> is a host page of this module (its own CSP) that holds the draft
//     (vesta-scene://draft/<token>) in a sandboxed frame like the desk, sends `init` with the real cast, and draws on
//     top what VeSTA draws (tags at the seats, wires between the anchors, a packet).
//   - The review walks the four states (two pictures 0.45 s apart each: the scene and a sheet of close-ups), sends a
//     message and its arrival, counts the frames painted, and collects console errors, blocked requests and
//     navigations. The window always closes (finally).
// render({ html, cast, outDir, isCancelled }) -> { ready, readyMs, fps, motion, still, errors, problems, warnings,
//   seats, anchors, shots: [{ name, label, file }], thumb } (pictures in outDir, JPEG).
const fs = require('node:fs'),
  path = require('node:path');
const { randomBytes } = require('node:crypto');
const S = require('../shared/team-scene.cjs');
const R = require('./scene-review.cjs');
const { SCHEME, headers } = require('./scenes.cjs');

const PARTITION = 'vesta-scene-review'; // no "persist:": in memory only
const ALLOWED = /^(?:vesta-scene|data|blob):/i;
const W = S.STAGE_W,
  H = S.STAGE_H;
const HOST_CSP =
  "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; frame-src vesta-scene:; base-uri 'none'; form-action 'none'";
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const LABELS = R.STATE_NAMES;

// The host page: the frame, VeSTA's overlay and window.__probe (driven by the main process with executeJavaScript).
// The scene's own frames, measured INSIDE its frame for `ms`: how many requestAnimationFrame callbacks ran (fps) and how
// long the scene's own callbacks took per frame (its requestAnimationFrame is wrapped for the sample and put back). The
// window's paints say little: here the GPU makes almost any scene reach 60, while the same scene can crawl on a machine
// that draws in software; the time the scene's code takes per frame is what travels.
const FPS_SAMPLE_MS = 2000;
const FRAME_PROBE = (ms) =>
  `(() => new Promise((done) => {
  const raf = window.requestAnimationFrame, busy = [], ts = [], t0 = performance.now();
  let acc = 0, last = 0;
  window.requestAnimationFrame = (cb) => raf((t) => { const s = performance.now(); try { cb(t); } finally { acc += performance.now() - s; } });
  const tick = (t) => {
    if (last) busy.push(acc);
    acc = 0; last = t; ts.push(t);
    if (t - t0 < ${ms}) raf(tick); else { window.requestAnimationFrame = raf; done({ ts, busy }); }
  };
  raf(tick);
}))()`;
// Only in the review: every 2D canvas of the scene draws on the CPU (willReadFrequently), as on a machine without GPU
// acceleration. With the GPU almost any scene keeps 60 fps here; drawing in software is what shows a scene too heavy
// (big blurs, shadows, gradients redone every frame), and the measured frame rate then means something.
const CANVAS_SHIM =
  '<script>(() => { const g = HTMLCanvasElement.prototype.getContext; HTMLCanvasElement.prototype.getContext = function (t, o) {' +
  " return g.call(this, t, t === '2d' ? Object.assign({}, o, { willReadFrequently: true }) : o); }; })();</script>";
function softwareCanvas(html) {
  const m = /^\s*<!doctype[^>]*>/i.exec(html);
  return m ? m[0] + CANVAS_SHIM + html.slice(m[0].length) : CANVAS_SHIM + html;
}
async function sceneFrames(wc, draftUrl, ms) {
  const frame = (wc.mainFrame.framesInSubtree || []).find((f) => f !== wc.mainFrame && f.url === draftUrl);
  if (!frame) return null;
  const r = await Promise.race([
    frame.executeJavaScript(FRAME_PROBE(ms)).catch(() => null),
    new Promise((r) => setTimeout(() => r(null), ms + 3000)),
  ]);
  if (!r || !Array.isArray(r.ts)) return null;
  const { ts, busy } = r;
  if (ts.length < 2) return { fps: 0, slow: 0, worst: ms, busyMs: 0, busyP95: 0 };
  const gaps = ts.slice(1).map((t, i) => t - ts[i]);
  const sorted = [...busy].sort((x, y) => x - y);
  const round1 = (n) => Math.round(n * 10) / 10;
  return {
    fps: Math.round(((ts.length - 1) * 1000) / (ts[ts.length - 1] - ts[0])),
    slow: gaps.filter((g) => g > 50).length,
    worst: Math.round(Math.max(...gaps)),
    busyMs: round1(busy.reduce((n, x) => n + x, 0) / (busy.length || 1)),
    busyP95: round1(sorted[Math.floor(sorted.length * 0.95)] || 0),
  };
}
function hostPage(token, cast) {
  const data = JSON.stringify({ members: cast, labels: LABELS }).replace(/</g, '\\u003c');
  return `<!doctype html><html lang="pt-BR"><head><meta charset="utf-8"><title>Revisão da cena</title><style>
html,body{margin:0;width:${W}px;height:${H}px;overflow:hidden;background:#000}
#stage{position:fixed;left:0;top:0;width:${W}px;height:${H}px}
iframe{position:absolute;inset:0;width:100%;height:100%;border:0}
svg{position:absolute;inset:0;width:100%;height:100%;pointer-events:none}
.casing{fill:none;stroke:rgba(8,8,12,.7);stroke-width:5.5;stroke-linecap:round}
.core{fill:none;stroke:rgba(255,255,255,.92);stroke-width:2;stroke-dasharray:3 7;stroke-linecap:round}
.hot .core{stroke-dasharray:14 8;stroke-width:3}
.pk{fill:#fff;stroke:rgba(8,8,12,.85);stroke-width:2.5}
.tag{position:absolute;transform:translateX(-50%);display:flex;gap:8px;align-items:center;white-space:nowrap;
 font:700 13px/1.3 Consolas,ui-monospace,monospace;color:#fff;background:rgba(12,12,16,.78);border:1px solid rgba(255,255,255,.35);
 padding:6px 12px;border-radius:99px}
.tag small{font-weight:400;color:#ccc}.tag i{width:8px;height:8px;border-radius:50%;background:#aaa}
</style><meta http-equiv="Content-Security-Policy" content="${HOST_CSP}"></head><body>
<div id="stage"><iframe sandbox="allow-scripts" referrerpolicy="no-referrer" allow="" tabindex="-1"
 src="${SCHEME}://draft/${token}"></iframe><svg id="wires"></svg><div id="tags"></div></div>
<script>
const D = ${data};
const f = document.querySelector('iframe');
const P = (window.__probe = { loads: 0, t0: 0, readyMs: 0, ready: null, states: {} });
const post = (m) => f.contentWindow && f.contentWindow.postMessage(m, '*');
const plain = (d) => { try { const s = JSON.stringify(d); return s.length < 65536 ? JSON.parse(s) : null; } catch { return null; } };
f.addEventListener('load', () => {
  if (++P.loads > 1) return;
  P.t0 = performance.now();
  post({ type: 'init', members: D.members, reducedMotion: false });
});
addEventListener('message', (e) => {
  if (e.source !== f.contentWindow || !e.data || P.loads !== 1) return;
  if (e.data.type === 'ready' && !P.ready) { P.ready = plain(e.data); P.readyMs = Math.round(performance.now() - P.t0); }
});
const NS = 'http://www.w3.org/2000/svg';
const el = (t, a, p) => { const n = document.createElementNS(NS, t); for (const k in a) n.setAttribute(k, a[k]); p.appendChild(n); return n; };
function curve([x1, y1], [x2, y2]) {
  const dx = x2 - x1, dy = y2 - y1, len = Math.hypot(dx, dy) || 1, nx = -dy / len, ny = dx / len;
  const bend = Math.min(140, len * 0.22), lift = 40;
  return 'M' + x1 + ',' + y1 + ' C' + (x1 + dx * 0.3 + nx * bend) + ',' + (y1 + dy * 0.3 + ny * bend - lift) + ' ' +
    (x1 + dx * 0.7 + nx * bend) + ',' + (y1 + dy * 0.7 + ny * bend - lift) + ' ' + x2 + ',' + y2;
}
P.layout = (seats, anchors) => {
  P.seats = seats; P.anchors = anchors; P.wires = {};
  const svg = document.getElementById('wires'), tags = document.getElementById('tags');
  const lead = (D.members.find((m) => m.lead) || D.members[0]).id;
  for (const m of D.members) {
    if (m.id === lead) continue;
    const g = el('g', {}, svg), d = curve(anchors[lead], anchors[m.id]);
    el('path', { class: 'casing', d }, g);
    P.wires[m.id] = { g, path: el('path', { class: 'core', d }, g) };
  }
  for (const m of D.members) {
    const t = document.createElement('div');
    t.className = 'tag';
    t.style.left = seats[m.id].x + 'px';
    t.style.top = seats[m.id].y + 'px';
    t.innerHTML = '<i></i><b></b><small></small>';
    t.querySelector('b').textContent = m.name;
    tags.appendChild(t);
    P.states[m.id] = t;
  }
};
P.set = (st) => {
  for (const m of D.members) {
    post({ type: 'state', id: m.id, state: st });
    if (P.states[m.id]) P.states[m.id].querySelector('small').textContent = D.labels[st] || st;
  }
};
P.send = (from, to, kind) => {
  post({ type: 'message', from, to, kind });
  const w = P.wires[from === (D.members.find((m) => m.lead) || D.members[0]).id ? to : from];
  if (!w) return;
  w.g.classList.add('hot');
  const pk = el('circle', { class: 'pk', r: 7 }, document.getElementById('wires'));
  const len = w.path.getTotalLength(), t0 = performance.now();
  const step = (t) => {
    const e = Math.min(1, (t - t0) / 1500), p = w.path.getPointAtLength(len * e);
    pk.setAttribute('cx', p.x); pk.setAttribute('cy', p.y);
    if (e < 1) requestAnimationFrame(step);
    else { pk.remove(); w.g.classList.remove('hot'); }
  };
  requestAnimationFrame(step);
  setTimeout(() => post({ type: 'arrive', from, to, kind }), 1600);
};
</script></body></html>`;
}

// A picture of the window: { bitmap (BGRA), width, height } from the next painted frame (a still page is asked to
// paint), or from capturePage when no frame comes.
function grabber(win) {
  let want = null;
  win.webContents.on('paint', (_e, _dirty, image) => {
    if (!want) return;
    const w = want;
    want = null;
    const { width, height } = image.getSize();
    w({ bitmap: image.toBitmap(), width, height });
  });
  return async () => {
    const got = new Promise((r) => (want = r));
    win.webContents.invalidate();
    const shot = await Promise.race([got, wait(1500).then(() => null)]);
    if (shot) return shot;
    want = null;
    const img = await win.webContents.capturePage();
    const { width, height } = img.getSize();
    return { bitmap: img.toBitmap(), width, height };
  };
}

function createSceneRenderer({ electron = require('electron') } = {}) {
  const { BrowserWindow, nativeImage, session } = electron;
  const pages = new Map(); // token -> { host, html }
  let current = null; // the render collecting blocked requests
  let ses = null;
  function setup() {
    if (ses) return ses;
    ses = session.fromPartition(PARTITION, { cache: false });
    ses.setPermissionRequestHandler((_wc, _p, done) => done(false));
    ses.setPermissionCheckHandler(() => false);
    ses.on('will-download', (e) => e.preventDefault());
    // A dead proxy: whatever escapes webRequest (WebRTC TURN over TCP/TLS) has nowhere to go.
    ses.setProxy({
      proxyRules: 'http=127.0.0.1:9;https=127.0.0.1:9;socks=127.0.0.1:9',
      proxyBypassRules: '<-loopback>',
    });
    ses.webRequest.onBeforeRequest({ urls: ['<all_urls>'] }, (d, cb) => {
      const ok = ALLOWED.test(d.url);
      if (!ok) current?.blocked.push(String(d.url).slice(0, 200));
      cb({ cancel: !ok });
    });
    ses.protocol.handle(SCHEME, (request) => {
      let u;
      try {
        u = new URL(request.url);
      } catch {
        u = null;
      }
      const page = u && request.method === 'GET' ? pages.get(u.pathname.slice(1)) : null;
      const body = page && (u.hostname === 'host' ? page.host : u.hostname === 'draft' ? page.html : null);
      if (body == null) return new Response('', { status: 404, headers: { 'x-content-type-options': 'nosniff' } });
      // The draft gets the scene's own headers (CSP with sandbox, as on the desk); the host page its own.
      return new Response(body, {
        headers: u.hostname === 'draft' ? headers : { ...headers, 'content-security-policy': HOST_CSP },
      });
    });
    return ses;
  }

  const image = (shot) => nativeImage.createFromBitmap(shot.bitmap, { width: shot.width, height: shot.height });
  const save = (img, file, width = 1280) => fs.writeFileSync(file, img.resize({ width, quality: 'good' }).toJPEG(82));
  // Close-ups of each member around its anchor (the scene's coordinates, scaled to the picture).
  function crops(shot, layout, cast) {
    const k = shot.width / W;
    const img = image(shot);
    return cast.map((m) => {
      const [ax, ay] = layout.anchors[m.id];
      const seat = layout.seats[m.id];
      const x0 = Math.max(0, ax - 170),
        x1 = Math.min(W, ax + 170);
      const y0 = Math.max(0, Math.min(ay, seat.y) - 240),
        y1 = Math.min(H, Math.max(seat.y + 40, ay + 60));
      const rect = {
        x: Math.round(x0 * k),
        y: Math.round(y0 * k),
        width: Math.max(1, Math.round((x1 - x0) * k)),
        height: Math.max(1, Math.round((y1 - y0) * k)),
      };
      return img.crop(rect).resize({ height: 240, quality: 'good' });
    });
  }
  // Two rows (t and t + 0.45 s) of close-ups, side by side, as one picture.
  function sheet(top, bottom) {
    const gap = 6,
      h = 240;
    const width = top.reduce((n, i) => n + i.getSize().width + gap, 0) || 1;
    const height = h * 2 + gap;
    const out = Buffer.alloc(width * height * 4);
    for (let i = 3; i < out.length; i += 4) (out[i - 3] = 34), (out[i - 2] = 34), (out[i - 1] = 34), (out[i] = 255);
    let x = 0;
    top.forEach((a, i) => {
      for (const [img, y] of [
        [a, 0],
        [bottom[i], h + gap],
      ]) {
        const { width: w, height: hh } = img.getSize();
        const src = img.toBitmap();
        for (let row = 0; row < Math.min(hh, h); row++)
          src.copy(out, ((y + row) * width + x) * 4, row * w * 4, row * w * 4 + w * 4);
      }
      x += a.getSize().width + gap;
    });
    return nativeImage.createFromBitmap(out, { width, height });
  }

  let queue = Promise.resolve();
  // One render at a time.
  function render(opts) {
    const run = queue.then(() => renderOne(opts));
    queue = run.catch(() => {});
    return run;
  }
  async function renderOne({ html, cast, outDir, isCancelled = () => false, settleMs = 1300 }) {
    setup();
    fs.mkdirSync(outDir, { recursive: true });
    const token = randomBytes(16).toString('hex');
    pages.set(token, { host: hostPage(token, cast), html: softwareCanvas(html) });
    const result = {
      ready: false,
      readyMs: null,
      fps: null,
      motion: {},
      still: {},
      errors: [],
      problems: [],
      warnings: [],
      shots: [],
      bytes: Buffer.byteLength(html),
    };
    const me = (current = { blocked: [] });
    const console_ = [];
    const ids = cast.map((m) => m.id);
    const draftUrl = SCHEME + '://draft/' + token;
    let navigated = '';
    let gone = '';
    let frames = 0;
    const win = new BrowserWindow({
      show: false,
      width: W,
      height: H,
      useContentSize: true,
      frame: false,
      skipTaskbar: true,
      focusable: false,
      paintWhenInitiallyHidden: true,
      webPreferences: {
        offscreen: true,
        session: ses,
        sandbox: true,
        contextIsolation: true,
        nodeIntegration: false,
        backgroundThrottling: false,
        spellcheck: false,
        devTools: false,
        zoomFactor: 1,
      },
    });
    const stopIf = () => {
      if (isCancelled()) throw Object.assign(new Error('Cancelado.'), { cancelled: true });
    };
    const fail = (msg) => !result.errors.includes(msg) && result.errors.push(msg);
    try {
      const wc = win.webContents;
      wc.setFrameRate(60);
      wc.setAudioMuted(true);
      // WebRTC escapes webRequest: without a proxy this leaves it no UDP, so a scene cannot reach the network through it.
      wc.setWebRTCIPHandlingPolicy('disable_non_proxied_udp');
      wc.setWindowOpenHandler(() => ({ action: 'deny' }));
      wc.on('will-navigate', (e) => e.preventDefault());
      wc.on('will-frame-navigate', (e) => {
        if (e.isMainFrame || e.url === draftUrl) return;
        e.preventDefault();
        navigated ||= String(e.url).slice(0, 200);
      });
      wc.on('console-message', (e) => e.level === 'error' && console_.push(String(e.message).slice(0, 400)));
      wc.on('render-process-gone', (_e, d) => (gone = d?.reason || 'encerrado'));
      wc.on('paint', () => frames++);
      const grab = grabber(win);
      await win.loadURL(SCHEME + '://host/' + token);
      const probe = (js) => wc.executeJavaScript(js, true);
      const t0 = Date.now();
      let raw = null;
      while (Date.now() - t0 < S.READY_TIMEOUT_MS && !gone) {
        stopIf();
        raw = await probe('window.__probe.ready');
        if (raw) break;
        await wait(100);
      }
      const collect = async () => {
        // The frame loaded a second document: the scene tried to leave its page (the CSP stops it, the frame is lost).
        if (!gone && (await probe('window.__probe.loads').catch(() => 1)) > 1)
          fail('a cena tentou sair da própria página (navegação bloqueada)');
        for (const m of console_.splice(0)) fail('console: ' + m);
        for (const u of me.blocked.splice(0)) fail('a cena tentou acessar a rede (bloqueado): ' + u);
        if (navigated) fail('a cena tentou navegar para ' + navigated + ' (bloqueado)');
        if (gone) fail('a página da cena caiu (' + gone + ')');
      };
      if (!raw) {
        result.problems.push('a cena não mandou `ready` em ' + S.READY_TIMEOUT_MS / 1000 + ' s');
        const file = path.join(outDir, 'cena-sem-ready.jpg');
        const still = image(await grab());
        save(still, file);
        result.thumb = 'data:image/jpeg;base64,' + still.resize({ width: 320 }).toJPEG(70).toString('base64');
        result.shots.push({ name: 'cena-sem-ready.jpg', label: 'o que apareceu sem ready', file });
        await collect();
        return result;
      }
      result.ready = true;
      result.readyMs = await probe('window.__probe.readyMs');
      result.problems.push(...R.readyProblems(raw, ids));
      await collect();
      if (result.problems.length) return result;
      const layout = S.readSceneMessage(raw, ids);
      result.seats = layout.seats;
      result.anchors = layout.anchors;
      result.warnings.push(...R.layoutWarnings(layout, cast));
      await probe('window.__probe.layout(' + JSON.stringify(layout.seats) + ',' + JSON.stringify(layout.anchors) + ')');
      for (const st of S.STATES) {
        stopIf();
        await probe('window.__probe.set(' + JSON.stringify(st) + ')');
        await wait(settleMs);
        const a = await grab();
        await wait(450);
        const b = await grab();
        result.motion[st] = R.changedPct(a.bitmap, b.bitmap);
        const ca = crops(a, layout, cast),
          cb = crops(b, layout, cast);
        result.still[st] = cast
          .filter((m, i) => R.changedPct(ca[i].toBitmap(), cb[i].toBitmap()) < 0.05)
          .map((m) => m.name);
        const scene = path.join(outDir, 'cena-' + st + '.jpg'),
          sh = path.join(outDir, 'folha-' + st + '.jpg');
        save(image(a), scene);
        fs.writeFileSync(sh, sheet(ca, cb).toJPEG(82));
        result.shots.push(
          { name: 'cena-' + st + '.jpg', label: 'a mesa inteira com todos "' + LABELS[st] + '"', file: scene },
          {
            name: 'folha-' + st + '.jpg',
            label: 'close de cada personagem "' + LABELS[st] + '": linha de cima e de baixo com 0,45 s de diferença',
            file: sh,
          }
        );
      }
      stopIf();
      const lead = (cast.find((m) => m.lead) || cast[0]).id;
      const to = (cast.find((m) => m.id !== lead && m.id !== S.HUMAN) || { id: S.HUMAN }).id;
      await probe('window.__probe.set("working")');
      await wait(600);
      await probe('window.__probe.send(' + JSON.stringify(lead) + ',' + JSON.stringify(to) + ',"task")');
      await wait(800);
      const msgFile = path.join(outDir, 'cena-mensagem.jpg');
      save(image(await grab()), msgFile);
      await wait(1200);
      const arrFile = path.join(outDir, 'cena-chegada.jpg');
      const arrival = await grab();
      save(image(arrival), arrFile);
      result.shots.push(
        { name: 'cena-mensagem.jpg', label: 'uma mensagem (task) do líder no meio do fio', file: msgFile },
        { name: 'cena-chegada.jpg', label: 'logo depois de a mensagem chegar (evento arrive)', file: arrFile }
      );
      stopIf();
      frames = 0;
      // The real frame rate is the scene's own: requestAnimationFrame counted INSIDE its frame for 2 s (the window's
      // paints would stay near 60 while the scene's main thread lags: the overlay and the compositor keep painting).
      const inside = await sceneFrames(wc, draftUrl, FPS_SAMPLE_MS);
      result.paints = Math.round(frames / (FPS_SAMPLE_MS / 1000));
      if (inside) {
        result.fps = inside.fps;
        result.slowFrames = inside.slow;
        result.worstFrameMs = inside.worst;
        result.busyMs = inside.busyMs;
        result.busyP95 = inside.busyP95;
      } else result.fps = result.paints;
      result.thumb = 'data:image/jpeg;base64,' + image(arrival).resize({ width: 320 }).toJPEG(70).toString('base64');
      await collect();
      return result;
    } finally {
      if (current === me) current = null;
      pages.delete(token);
      if (!win.isDestroyed()) win.destroy();
      await ses.clearStorageData().catch(() => {});
    }
  }
  return { render };
}

module.exports = { createSceneRenderer, hostPage, softwareCanvas, PARTITION, ALLOWED, HOST_CSP };
