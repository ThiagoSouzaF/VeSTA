// The vesta-preview:// scheme: the HTML preview of the files panel runs scripts only from here. A srcdoc frame would
// inherit the app's own Content-Security-Policy (script-src 'self') and could never run an inline script; a document
// from its own scheme has its own policy (the <meta> the renderer put first) and an opaque origin under `sandbox`.
// It serves only what the renderer parked with `filePreview`, by an unguessable token; it reads nothing from disk.
const crypto = require('node:crypto');

const SCHEME = 'vesta-preview';
const KEEP = 8;
const MAX_CHARS = 3 * 1024 * 1024;
const privileges = { scheme: SCHEME, privileges: { standard: true, secure: true } };

function createPreviewStore() {
  const docs = new Map();
  return {
    add(html) {
      const text = String(html || '').slice(0, MAX_CHARS);
      const token = crypto.randomBytes(12).toString('hex');
      docs.set(token, text);
      while (docs.size > KEEP) docs.delete(docs.keys().next().value);
      return token;
    },
    get: (token) => docs.get(token) ?? null,
    url: (token) => SCHEME + '://p/' + token,
  };
}

// After app ready. `store` is ctx.filePreviews.
function handleScheme(protocol, store) {
  protocol.handle(SCHEME, (request) => {
    const u = new URL(request.url);
    const doc = u.hostname === 'p' ? store.get(u.pathname.slice(1)) : null;
    if (doc === null) return new Response('', { status: 404 });
    return new Response(doc, {
      headers: {
        'content-type': 'text/html; charset=utf-8',
        // Enforced here too, not only by the renderer's <meta> and the frame's attribute: nothing from the network,
        // and an opaque sandbox even if the document were ever opened outside the frame.
        'content-security-policy':
          "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; sandbox allow-scripts",
        'x-content-type-options': 'nosniff',
        'cache-control': 'no-store',
      },
    });
  });
}

module.exports = { SCHEME, privileges, createPreviewStore, handleScheme };
