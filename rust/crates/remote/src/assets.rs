//! Os arquivos prontos do app do celular.

use std::{io::Write, path::Path};

use flate2::{Compression, write::GzEncoder};
use hyper::body::Bytes;

use crate::http::{Reply, fail, reply, set};

/// Só estes tipos saem da pasta.
const TYPES: [(&str, &str, bool); 11] = [
    ("html", "text/html; charset=utf-8", true),
    ("js", "text/javascript; charset=utf-8", true),
    ("css", "text/css; charset=utf-8", true),
    ("json", "application/json; charset=utf-8", true),
    ("webmanifest", "application/manifest+json; charset=utf-8", true),
    ("svg", "image/svg+xml", true),
    ("webp", "image/webp", false),
    ("woff2", "font/woff2", false),
    ("woff", "font/woff", false),
    ("png", "image/png", false),
    ("ico", "image/x-icon", false),
];

/// `decodeURIComponent`; `None` quando malformado.
pub fn percent_decode(text: &str) -> Option<String> {
    let mut bytes = text.bytes();
    let mut out = Vec::new();
    while let Some(b) = bytes.next() {
        if b != b'%' {
            out.push(b);
            continue;
        }
        let digit = |b: Option<u8>| char::from(b?).to_digit(16);
        let (high, low) = (digit(bytes.next())?, digit(bytes.next())?);
        out.push((high * 16 + low) as u8);
    }
    String::from_utf8(out).ok()
}

/// O pedido como caminho relativo seguro: sem subir de pasta, sem unidade (`C:`), sem fluxos do NTFS.
fn relative(path: &str) -> Option<String> {
    let path = percent_decode(path)?;
    let path = path.strip_prefix('/')?;
    if path.is_empty() {
        return Some("index.html".into());
    }
    let bad = |part: &str| part.is_empty() || part.starts_with('.') || part.ends_with(['.', ' ']);
    let odd = |c: char| c.is_control() || matches!(c, '\\' | ':');
    (!path.chars().any(odd) && !path.split('/').any(bad)).then(|| path.into())
}

/// Lê o arquivo, só se ele estiver mesmo dentro da pasta (atalhos para fora não valem).
fn load(web: &Path, path: &str, gzip: bool) -> Option<(Vec<u8>, bool)> {
    let root = web.canonicalize().ok()?;
    let file = root.join(path).canonicalize().ok()?;
    if !file.starts_with(&root) || !file.is_file() {
        return None;
    }
    let raw = std::fs::read(file).ok()?;
    if !gzip || raw.len() <= 1024 {
        return Some((raw, false));
    }
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw).ok()?;
    Some((encoder.finish().ok()?, true))
}

pub async fn serve(web: &Path, path: &str, gzip: bool, head: bool) -> Reply {
    if !web.is_dir() {
        return reply(503, "text/plain; charset=utf-8", "O app do celular não veio com esta instalação.");
    }
    let Some(path) = relative(path) else { return fail(400, "Caminho inválido") };
    let extension = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let Some((_, mime, text)) = TYPES.iter().find(|(e, ..)| *e == extension) else {
        return fail(404, "Não encontrado");
    };
    let (web, wanted, gzip) = (web.to_owned(), path.clone(), gzip && *text);
    let loaded = tokio::task::spawn_blocking(move || load(&web, &wanted, gzip)).await;
    let Some((body, zipped)) = loaded.ok().flatten() else { return fail(404, "Não encontrado") };
    let length = body.len();
    let mut response = reply(200, mime, if head { Bytes::new() } else { body.into() });
    if head {
        set(&mut response, "content-length", &length.to_string());
    }
    // Os de `assets/` têm o hash no nome.
    let cache = if path.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    set(&mut response, "cache-control", cache);
    set(&mut response, "vary", "Accept-Encoding");
    if path == "sw.js" {
        set(&mut response, "service-worker-allowed", "/");
    }
    if zipped {
        set(&mut response, "content-encoding", "gzip");
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_cannot_leave_the_folder() {
        assert_eq!(relative("/").unwrap(), "index.html");
        assert_eq!(relative("/assets/a-1.js").unwrap(), "assets/a-1.js");
        for bad in [
            "/../x.js",
            "/%2e%2e/x.js",
            "/a/..%2f..%2fx.js",
            "/..%5cx.js",
            "/C:/x.js",
            "/a.js::$DATA",
            "//host/x.js",
            "/a%00.js",
            "/%zz",
            "/.env.json",
            "/a.js.",
        ] {
            assert!(relative(bad).is_none(), "{bad}");
        }
        assert_eq!(percent_decode("foto%20%C3%A9.png").unwrap(), "foto é.png");
    }
}
