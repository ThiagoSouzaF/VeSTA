//! Os arquivos da pasta de um chat: a pasta de trabalho dele ou a do projeto. A raiz nunca vem da tela; todo caminho
//! é relativo a ela, com `/`.

use crate::request;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub dir: bool,
    pub size: u64,
    pub modified: i64,
    /// Pasta pesada (`node_modules`, `target`...): aparece, mas a árvore não a abre sozinha.
    pub heavy: bool,
    /// Atalho que sai da pasta: aparece, mas não abre.
    pub blocked: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Listing {
    /// A conversa não tem pasta (Espaço pessoal).
    pub no_project: bool,
    pub path: String,
    pub entries: Vec<Entry>,
    pub truncated: bool,
    pub total: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Found {
    pub paths: Vec<String>,
    pub truncated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Latin1,
}

#[derive(Clone, Debug)]
pub struct TextFile {
    pub path: String,
    /// Sempre com quebras `\n`; a gravação devolve as que o arquivo tinha.
    pub text: String,
    pub bom: bool,
    pub encoding: Encoding,
    pub crlf: bool,
    /// Passe em [`WriteText::version`] para não sobrescrever uma mudança feita por fora.
    pub version: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Written {
    Saved {
        version: String,
        size: u64,
    },
    /// O disco mudou desde a leitura e nada foi gravado. `version: None` quer dizer que o arquivo sumiu.
    Conflict {
        version: Option<String>,
    },
}

/// Uma pasta só; `dir` vazio é a raiz.
pub struct ListDir {
    pub chat: String,
    pub dir: String,
}
/// Arquivos cujo caminho contém o texto, sem diferenciar maiúsculas.
pub struct SearchFiles {
    pub chat: String,
    pub query: String,
}
pub struct ReadText {
    pub chat: String,
    pub path: String,
}
/// `version: None` cria um arquivo novo.
pub struct WriteText {
    pub chat: String,
    pub path: String,
    pub text: String,
    pub version: Option<String>,
}

/// Desenha diagramas mermaid, um por texto, no navegador deste computador.
pub struct ShowDiagrams(pub Vec<String>);

request! {
    ShowDiagrams => ();
    ListDir => Listing;
    SearchFiles => Found;
    ReadText => TextFile;
    WriteText => Written;
}
