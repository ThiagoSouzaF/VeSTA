//! Versões novas do VeSTA. Nada é baixado sem a pessoa pedir.

use crate::request;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Release {
    pub version: String,
    pub tag: String,
    pub notes: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UpdateCheck {
    Available(Release),
    /// Esta já é a versão mais nova.
    Current,
    /// Não dá para saber ou para atualizar, com o motivo.
    Unavailable(String),
}

pub struct CheckUpdate;
/// Baixa, confere e abre o instalador. Quem pediu fecha o app em seguida: o instalador o abre de novo.
pub struct InstallUpdate(pub Release);

request! {
    CheckUpdate => UpdateCheck;
    InstallUpdate => ();
}
