//! Os diagramas mermaid de uma resposta, desenhados numa página local que abre no navegador.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::Result;
use vesta_contract::new_id;

use crate::open;

const DRAW: &str = "mermaid.initialize({startOnLoad:true,securityLevel:'strict',theme:'neutral'})";

#[derive(Clone)]
pub struct Diagrams {
    /// O mermaid que vem com o VeSTA.
    pub library: PathBuf,
    pub dir: PathBuf,
}

impl Diagrams {
    pub fn show(&self, sources: &[String]) -> Result<()> {
        // As páginas anteriores já foram lidas pelo navegador.
        let _ = fs::remove_dir_all(&self.dir);
        fs::create_dir_all(&self.dir)?;
        let page = self.dir.join(format!("{}.html", new_id()));
        fs::write(&page, html(&self.library, sources))?;
        open::launch(&page)
    }
}

/// A página não acessa a rede e só roda os dois scripts daqui: o texto da IA nunca vira código.
fn html(library: &Path, sources: &[String]) -> String {
    let nonce = new_id();
    let figures: String =
        sources.iter().map(|s| format!("<pre class=\"mermaid\">{}</pre>\n", escape(s))).collect();
    let library =
        escape(&library.to_string_lossy().replace('\\', "/").replace('%', "%25").replace('#', "%23"));
    format!(
        "<!doctype html><html lang=\"pt-BR\"><meta charset=\"utf-8\"><title>Diagrama - VeSTA</title>\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; \
         script-src 'nonce-{nonce}'\">\
         <style>body{{margin:2rem;background:#fff;color:#000;font-family:sans-serif}}\
         pre{{border:2px solid #000;box-shadow:6px 6px 0 #000;padding:1.5rem;margin:0 0 2rem;overflow:auto}}</style>\
         {figures}<script nonce=\"{nonce}\" src=\"file:///{library}\"></script>\
         <script nonce=\"{nonce}\">{DRAW}</script></html>"
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_source_of_a_diagram_never_becomes_html() {
        let page =
            html(Path::new(r"C:\a b\mermaid.min.js"), &["graph TD; A-->B</pre><script>x</script>".into()]);
        assert!(page.contains("A--&gt;B&lt;/pre&gt;&lt;script&gt;x"));
        assert!(page.contains("src=\"file:///C:/a b/mermaid.min.js\""));
        assert_eq!(page.matches("<script").count(), 2);
    }
}
