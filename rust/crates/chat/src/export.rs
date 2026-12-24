use anyhow::Result;
use vesta_contract::chat::Role;
use vesta_store::Store;

pub fn markdown(store: &Store, id: &str) -> Result<String> {
    let chat = store.chat(id)?;
    let mut out = format!("# {}\n", chat.title);
    for message in store.messages(id, None, i32::MAX as usize)?.messages {
        if message.text.is_empty() {
            continue;
        }
        let author = match message.role {
            Role::User => "Você",
            Role::Assistant => message.provider.unwrap_or(chat.provider).name(),
        };
        out += &format!("\n## {author}\n\n{}\n", message.text);
    }
    Ok(out)
}
