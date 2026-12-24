use serde::{Deserialize, Serialize};

use crate::{Extra, request};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    pub created_at: i64,
    #[serde(flatten)]
    pub extra: Extra,
}

pub struct Projects;
/// Conecta uma pasta. Uma pasta já conectada devolve o projeto que existe.
pub struct AddProject {
    pub path: String,
}

request! {
    Projects => Vec<Project>;
    AddProject => Project;
}
