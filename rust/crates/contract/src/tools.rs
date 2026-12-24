//! As ferramentas (MCP) que o próprio VeSTA oferece às IAs das conversas.

use crate::request;

/// Um servidor MCP local. O `token` é o escopo: ele vale para um chat só.
#[derive(Clone, Debug)]
pub struct ToolServer {
    pub name: String,
    pub url: String,
    pub token: String,
    /// A variável de ambiente que leva o token até a IA.
    pub token_env: String,
}

#[derive(Clone, Debug, Default)]
pub struct Toolbox {
    pub servers: Vec<ToolServer>,
    /// Como usar cada um; vai uma vez por sessão da IA.
    pub hints: Vec<String>,
}

pub struct ToolsFor {
    pub chat: String,
}

request! {
    ToolsFor => Toolbox;
}

/// Uma tela que uma conversa pediu para abrir, para a pessoa fazer (ou ver) o que só ela pode. Atendido pela interface.
#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    /// A seção das Preferências: `appearance`, `memory`, `follow`, `backup`, `remote`, `data` ou `updates`.
    Settings(String),
    Quest(String),
}

pub struct OpenScreen(pub Screen);
/// Um aviso rápido: conta à pessoa o que uma conversa mudou no VeSTA. Atendido pela interface.
pub struct Notify(pub String);

request! {
    OpenScreen => ();
    Notify => ();
}
