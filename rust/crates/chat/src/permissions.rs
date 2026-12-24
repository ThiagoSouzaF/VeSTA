//! Os pedidos das IAs que esperam a pessoa, e o que ela já liberou em cada chat.

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard},
};

use anyhow::{Context, Result};
use tokio::sync::oneshot;
use vesta_ai::{Answer, Ask};
use vesta_contract::{Event, ai::Provider, chat::*, new_id, now};

use crate::Chats;

#[derive(Default)]
pub struct Permissions(Mutex<HashMap<String, Pending>>);

struct Pending {
    permission: Permission,
    rule: String,
    reply: oneshot::Sender<Answer>,
}

/// A chave gravada no chat e como ela é dita à pessoa.
struct Rule {
    key: String,
    label: String,
}

impl Permissions {
    fn pending(&self) -> MutexGuard<'_, HashMap<String, Pending>> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Registra o pedido. Se a pessoa já liberou esse tipo de ação no chat, responde na hora.
    pub fn ask(
        &self,
        chat: &ChatHead,
        provider: Provider,
        ask: Ask,
        reply: oneshot::Sender<Answer>,
    ) -> Permission {
        let command = plain_command(&ask.command);
        let rule = rule_for(&ask.tool, &command);
        let mut permission = Permission {
            id: new_id(),
            chat_id: chat.id.clone(),
            provider,
            tool: clip(&ask.tool, 80),
            title: clip(&ask.title, 200),
            command: clip(&command, 4000),
            detail: clip(&ask.detail, 4000),
            subagent: clip(&ask.subagent, 200),
            rule: rule.label,
            created_at: now(),
            answered_at: None,
            status: PermissionStatus::Pending,
        };
        if chat.permission_rules.contains(&rule.key) {
            permission.status = PermissionStatus::Auto;
            permission.answered_at = Some(now());
            // Se a IA já desistiu do pedido, não há a quem responder.
            let _ = reply.send(Answer { allow: true, message: String::new() });
        } else {
            let pending = Pending { permission: permission.clone(), rule: rule.key, reply };
            self.pending().insert(permission.id.clone(), pending);
        }
        permission
    }

    /// Nada fica esperando depois que a resposta para ou termina.
    pub fn cancel(&self, chats: &Chats, chat: &str, status: PermissionStatus) {
        let gone: Vec<Pending> =
            self.pending().extract_if(|_, p| p.permission.chat_id == chat).map(|(_, p)| p).collect();
        for Pending { mut permission, reply, .. } in gone {
            permission.status = status;
            permission.answered_at = Some(now());
            let _ = reply.send(Answer { allow: false, message: "A resposta foi interrompida.".into() });
            chats.hub.emit(Event::Permission(permission));
        }
    }
}

impl Chats {
    pub fn answer(&self, id: &str, decision: Decision) -> Result<()> {
        let pending = self.permissions.pending().remove(id);
        let Pending { mut permission, rule, reply } =
            pending.context("Este pedido já foi respondido ou expirou")?;
        permission.answered_at = Some(now());
        permission.status = match decision {
            Decision::Once => PermissionStatus::Allowed,
            Decision::Always => PermissionStatus::Always,
            Decision::Deny => PermissionStatus::Denied,
        };
        if decision == Decision::Always {
            let mut chat = self.store.chat(&permission.chat_id)?;
            chat.permission_rules.push(rule);
            self.save(&chat)?;
        }
        let allow = decision != Decision::Deny;
        let message = if allow { "" } else { "O usuário negou esta ação no VeSTA." };
        let _ = reply.send(Answer { allow, message: message.into() });
        self.hub.emit(Event::Permission(permission));
        Ok(())
    }
}

/// O Codex embrulha os comandos em `"...powershell.exe" -Command '<comando>'`: vale o de dentro.
fn plain_command(command: &str) -> String {
    let command = command.trim();
    let inner = || {
        let start = command.to_ascii_lowercase().find("powershell")?;
        let (_, rest) = command[start..].split_once("-Command ")?;
        let rest = rest.trim();
        let quote = rest.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
        rest.strip_prefix(quote)?.strip_suffix(quote)
    };
    inner().unwrap_or(command).trim().to_owned()
}

/// "Sempre neste chat" libera o mesmo programa (`npm ...`) ou a ferramenta inteira.
fn rule_for(tool: &str, command: &str) -> Rule {
    let word = command.split_whitespace().next().unwrap_or_default().trim_matches(['"', '\'']);
    let program = word.rsplit(['\\', '/']).next().unwrap_or_default().to_lowercase();
    if !program.is_empty() {
        return Rule { key: format!("cmd:{program}"), label: format!("comandos \"{program} …\"") };
    }
    let name = if tool.is_empty() { "ferramenta" } else { tool }.to_lowercase();
    let label = match name.as_str() {
        "edit" | "write" => "edições de arquivo".into(),
        _ => format!("a ferramenta {tool}"),
    };
    Rule { key: format!("tool:{name}"), label }
}

fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rule_covers_the_program_behind_the_command() {
        let key = |command: &str| rule_for("Bash", &plain_command(command)).key;
        assert_eq!(key("npm test"), "cmd:npm");
        assert_eq!(key(r#""C:\Windows\powershell.exe" -NoProfile -Command 'git status'"#), "cmd:git");
        assert_eq!(key(r"C:\bin\Node.exe a.js"), "cmd:node.exe");
        assert_eq!(key(""), "tool:bash");
    }
}
