//! Que arquivo é aceito, decidido pelo conteúdo, e o nome seguro com que ele é guardado.

use anyhow::{Result, bail};

use super::{AttachmentKind, MAX_DOCUMENT, MAX_IMAGE};

const IMAGES: [(&str, &str); 5] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
];
const TEXT_MIMES: [(&str, &str); 9] = [
    ("md", "text/markdown"),
    ("csv", "text/csv"),
    ("tsv", "text/tab-separated-values"),
    ("json", "application/json"),
    ("xml", "application/xml"),
    ("yaml", "application/yaml"),
    ("yml", "application/yaml"),
    ("html", "text/html"),
    ("htm", "text/html"),
];
const PLAIN: &str = "txt log css js jsx ts tsx mjs cjs py go java cs c cpp cc h hpp rs rb php sh bat ps1 sql scss kt \
                     swift lua toml ini cfg vue svelte r dart scala";
const OFFICE: [(&str, &str); 3] = [
    ("docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
    ("xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
    ("pptx", "application/vnd.openxmlformats-officedocument.presentationml.presentation"),
];

#[derive(Debug, PartialEq, Eq)]
pub struct Kind {
    pub kind: AttachmentKind,
    pub mime: &'static str,
}

fn lookup(table: &[(&str, &'static str)], ext: &str) -> Option<&'static str> {
    table.iter().find(|(e, _)| *e == ext).map(|(_, mime)| *mime)
}

fn text_mime(ext: &str) -> Option<&'static str> {
    lookup(&TEXT_MIMES, ext).or_else(|| PLAIN.split_whitespace().any(|e| e == ext).then_some("text/plain"))
}

/// Extensão cujo conteúdo pode ir dentro do pedido (o PDF não é texto).
pub(super) fn is_text(ext: &str) -> bool {
    text_mime(ext).is_some()
}

/// A extensão em minúsculas, sem o ponto. Um nome como `.env` não tem extensão.
pub fn ext_of(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    base.rfind('.').filter(|i| *i > 0).map(|i| base[i + 1..].to_lowercase()).unwrap_or_default()
}

/// Um nome que não sai da pasta nem cai num dispositivo do Windows.
pub fn sanitize_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let spaced: String = base
        .chars()
        .map(|c| match c {
            c if c.is_whitespace() => ' ',
            c if c.is_control() || "<>:\"|?*".contains(c) => '_',
            c => c,
        })
        .collect();
    let joined = spaced.split(' ').filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    let clean = joined.trim_matches(['.', ' ']);
    let (stem, ext) = clean.split_at(clean.rfind('.').filter(|i| *i > 0).unwrap_or(clean.len()));
    let guard = if is_device(stem) { "_" } else { "" };
    let stem: String = format!("{guard}{stem}").chars().take(80).collect();
    let stem = if stem.is_empty() { "arquivo" } else { &stem };
    format!("{stem}{}", ext.chars().take(12).collect::<String>())
}

fn is_device(stem: &str) -> bool {
    let s = stem.split('.').next().unwrap_or_default().trim_end().to_ascii_lowercase();
    let numbered = s.len() == 4
        && (s.starts_with("com") || s.starts_with("lpt"))
        && s.ends_with(|c: char| c.is_ascii_digit());
    matches!(s.as_str(), "con" | "prn" | "aux" | "nul") || numbered
}

fn sniff_image(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if head.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

/// Sem byte zero (a não ser em UTF-16 com marca) e quase sem caracteres de controle no começo.
fn looks_like_text(head: &[u8]) -> bool {
    let head = &head[..head.len().min(8192)];
    if head.starts_with(&[0xff, 0xfe]) || head.starts_with(&[0xfe, 0xff]) {
        return true;
    }
    let control = head.iter().filter(|b| **b < 32 && !matches!(b, 9 | 10 | 12 | 13)).count();
    !head.contains(&0) && control * 20 < head.len().max(1)
}

/// O que o arquivo é de verdade. `head` é o começo dele (8 KB bastam) e `size`, o tamanho inteiro.
pub fn classify(name: &str, head: &[u8], size: u64) -> Result<Kind> {
    let (ext, shown) = (ext_of(name), sanitize_name(name));
    if size == 0 {
        bail!("\"{shown}\" está vazio");
    }
    let (declared, found) = (lookup(&IMAGES, &ext), sniff_image(head));
    if declared.is_some() || found.is_some() {
        let Some(mime) = found else {
            bail!("\"{shown}\" não é uma imagem válida (png, jpg, gif ou webp)")
        };
        if declared != Some(mime) {
            bail!("\"{shown}\": a extensão não corresponde ao conteúdo da imagem");
        }
        if size > MAX_IMAGE {
            bail!("\"{shown}\" passa de 20 MB (limite para imagens)");
        }
        return Ok(Kind { kind: AttachmentKind::Image, mime });
    }
    let pdf = (ext == "pdf").then_some("application/pdf");
    let office = lookup(&OFFICE, &ext);
    let Some(mime) = pdf.or(office).or_else(|| text_mime(&ext)) else {
        bail!("Tipo de arquivo não suportado: \"{shown}\". Use imagem, PDF, texto, código ou Office.");
    };
    if size > MAX_DOCUMENT {
        bail!("\"{shown}\" passa de 30 MB (limite para documentos)");
    }
    if pdf.is_some() {
        if !head[..head.len().min(1024)].windows(5).any(|w| w == b"%PDF-") {
            bail!("\"{shown}\" não é um PDF válido");
        }
    } else if office.is_some() {
        if !head.starts_with(b"PK\x03\x04") {
            bail!("\"{shown}\" não é um arquivo {} válido", ext.to_uppercase());
        }
    } else if !looks_like_text(head) {
        bail!("\"{shown}\" não parece um arquivo de texto");
    }
    Ok(Kind { kind: AttachmentKind::Document, mime })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x01\x01\x01\x01";

    fn refused(name: &str, head: &[u8], size: u64, why: &str) {
        let error = classify(name, head, size).unwrap_err().to_string();
        assert!(error.contains(why), "{name}: {error}");
    }

    #[test]
    fn the_content_decides_what_is_accepted() {
        assert_eq!(classify("a.png", PNG, 12).unwrap().mime, "image/png");
        assert_eq!(classify("a.JPEG", &[0xff, 0xd8, 0xff, 0], 4).unwrap().mime, "image/jpeg");
        assert_eq!(classify("a.pdf", b"%PDF-1.4", 8).unwrap().mime, "application/pdf");
        assert_eq!(classify("a.docx", b"PK\x03\x04", 4).unwrap().kind, AttachmentKind::Document);
        assert_eq!(classify("a.rs", "ação\n".as_bytes(), 7).unwrap().mime, "text/plain");
        refused("x.png", b"texto", 5, "imagem válida");
        refused("x.jpg", PNG, 12, "não corresponde");
        refused("x.txt", PNG, 12, "não corresponde");
        refused("vazio.txt", b"", 0, "vazio");
        refused("big.png", PNG, MAX_IMAGE + 1, "20 MB");
        refused("big.pdf", b"%PDF-", MAX_DOCUMENT + 1, "30 MB");
        refused("a.pdf", b"hello", 5, "PDF válido");
        refused("a.docx", b"plain", 5, "DOCX válido");
        refused("a.txt", &[1, 2, 0, 3], 4, "não parece");
        refused("virus.exe", b"oi", 2, "não suportado");
        refused("semextensao", b"oi", 2, "não suportado");
    }

    #[test]
    fn a_name_never_leaves_the_folder_or_hits_a_device() {
        for (from, to) in [
            ("../../etc/passwd", "passwd"),
            ("C:\\Users\\x\\foto.png", "foto.png"),
            ("con.txt", "_con.txt"),
            ("NUL.tar.gz", "_NUL.tar.gz"),
            ("a<b>:\"|?*c.txt", "a_b______c.txt"),
            ("x\0y\n.png", "x_y .png"),
            ("...", "arquivo"),
            ("", "arquivo"),
        ] {
            assert_eq!(sanitize_name(from), to, "{from:?}");
        }
        assert!(sanitize_name(&format!("{}.png", "a".repeat(300))).len() <= 92);
    }
}
