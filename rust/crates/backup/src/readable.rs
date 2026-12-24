//! A parte do backup que abre em qualquer lugar, sem o VeSTA: conversas, preferências e o LEIA-ME em Markdown.

use chrono::{Local, TimeZone};
use vesta_contract::{
    ai::Provider,
    backup::Manifest,
    chat::{ChatHead, Message, Role, TurnStatus},
    project::Project,
};

fn when(at: i64) -> String {
    match Local.timestamp_millis_opt(at).single() {
        Some(date) if at != 0 => date.format("%d/%m/%Y %H:%M").to_string(),
        _ => String::new(),
    }
}

fn provider_name(provider: Provider) -> &'static str {
    match provider.id() {
        "claude" => "Claude",
        "codex" => "Codex",
        "opencode" => "OpenCode",
        other => other,
    }
}

fn author(chat: &ChatHead, message: &Message) -> String {
    if message.role == Role::User {
        return "Você".into();
    }
    // Respostas de antes de uma troca de IA carregam a própria; as outras são da IA atual do chat.
    let provider = message.provider.unwrap_or(chat.provider);
    let mut model = message.model.as_str();
    if model.is_empty() && provider == chat.provider {
        model = &chat.model;
    }
    let name = provider_name(provider);
    if model.is_empty() { name.into() } else { format!("{name} ({model})") }
}

pub fn chat_head(chat: &ChatHead, project: &str) -> String {
    let model = if chat.model.is_empty() { String::new() } else { format!(" · {}", chat.model) };
    let title = if chat.title.is_empty() { "Conversa" } else { &chat.title };
    let mut head = format!(
        "# {title}\n\n- IA: {}{model}\n- Projeto: {project}\n- Criada em: {}\n",
        provider_name(chat.provider),
        when(chat.created_at)
    );
    if chat.updated_at != 0 {
        head += &format!("- Última mensagem: {}\n", when(chat.updated_at));
    }
    head
}

/// Uma mensagem em Markdown; vazio quando ela não tem o que mostrar.
pub fn message(chat: &ChatHead, message: &Message) -> String {
    let attachments: Vec<&str> = message
        .extra
        .get("attachments")
        .and_then(|a| a.as_array())
        .into_iter()
        .flatten()
        .filter_map(|a| a.get("name")?.as_str())
        .collect();
    let error = message.error.as_deref().filter(|e| !e.is_empty());
    if message.text.is_empty() && attachments.is_empty() && error.is_none() {
        return String::new();
    }
    let mut out =
        format!("\n## {} · {}\n\n{}\n", author(chat, message), when(message.created_at), message.text);
    if !attachments.is_empty() {
        out += &format!("\nAnexos: {}\n", attachments.join(", "));
    }
    if let Some(error) = error.filter(|_| message.status != TurnStatus::Done) {
        out += &format!("\n> {error}\n");
    }
    out
}

/// O que a pessoa escreveu no app. O que as IAs aprenderam mora na memória, copiada à parte.
pub fn preferences(memories: &[serde_json::Value], projects: &[Project]) -> String {
    let field =
        |m: &serde_json::Value, key: &str| m.get(key).and_then(|v| v.as_str()).unwrap_or("").to_owned();
    let mut out =
        "# Suas preferências\n\n## Aprendidas pelas IAs\n\n_Estão nas páginas da pasta memoria-ia/._\n\n\
                   ## Escritas por você\n\n"
            .to_owned();
    let mut any = false;
    for memory in memories {
        let kind = field(memory, "kind");
        if !matches!(kind.as_str(), "" | "preference" | "note") {
            continue;
        }
        any = true;
        let id = field(memory, "projectId");
        let place = match projects.iter().find(|p| p.id == id) {
            _ if kind == "preference" => "todas as IAs",
            Some(project) => &project.name,
            None => "pessoal",
        };
        out += &format!("### {} ({place})\n\n{}\n\n", field(memory, "title"), field(memory, "body"));
    }
    if !any {
        out += "_Nenhuma._\n";
    }
    out
}

pub fn readme(manifest: &Manifest) -> String {
    format!(
        "# Backup do VeSTA\n\nFeito em {} pelo VeSTA {}.\n\n\
         Tudo aqui abre em qualquer editor de texto, sem o VeSTA:\n\n\
         - **conversas/**: {} conversas em Markdown, uma pasta por projeto.\n\
         - **preferencias.md**: o que você escreveu sobre como gosta de trabalhar.\n\
         - **memoria-ia/**: {} páginas de memória (sessões, decisões, regras e armadilhas).\n\n\
         A pasta **restaurar/** serve para o VeSTA voltar a este ponto (inclui anexos, skills, sistemas e as cenas das \
         equipes): em Preferências → Backup → \"Restaurar de um backup\", escolha este arquivo. O pareamento do celular \
         não vai no backup (pareie de novo depois de restaurar).\n",
        when(manifest.created_at),
        manifest.app_version,
        manifest.counts.chats,
        manifest.counts.wiki_pages
    )
}
