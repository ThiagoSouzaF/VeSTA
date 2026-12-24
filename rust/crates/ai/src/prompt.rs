//! O que vai para a IA numa mensagem, na forma que cada uma entende.

use std::fs;

use anyhow::{Context, Result};
use serde_json::{Value, json};
use vesta_contract::{
    ai::Provider,
    attachments::{Attachment, base64, claude_content, is_native, prompt_with},
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prompt {
    /// O que o VeSTA põe antes: histórico, instruções e memória.
    pub before: String,
    /// O que a pessoa escreveu.
    pub text: String,
    pub attachments: Vec<Attachment>,
}

impl From<&str> for Prompt {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}
impl From<String> for Prompt {
    fn from(text: String) -> Self {
        Self { text, ..Default::default() }
    }
}

impl Prompt {
    /// O texto inteiro. Os anexos aparecem pelo caminho, e os textos pequenos também pelo conteúdo.
    pub fn text_for(&self, provider: Provider) -> String {
        let body = prompt_with(provider, &self.text, &self.attachments, |a| fs::read_to_string(&a.path).ok());
        if self.before.is_empty() { body } else { format!("{}\n\n{body}", self.before) }
    }

    fn native(&self, provider: Provider) -> impl Iterator<Item = &Attachment> {
        self.attachments.iter().filter(move |a| is_native(provider, a))
    }

    pub(crate) fn for_claude(&self) -> Result<Value> {
        let files: Vec<_> =
            self.native(Provider::Claude).map(|a| Ok((a, read(a)?))).collect::<Result<_>>()?;
        let files: Vec<_> = files.iter().map(|(a, bytes)| (*a, bytes.as_slice())).collect();
        Ok(claude_content(&self.text_for(Provider::Claude), &files))
    }

    pub(crate) fn for_codex(&self) -> Value {
        let images = self.native(Provider::Codex).map(|a| json!({ "type": "localImage", "path": a.path }));
        let text = json!({ "type": "text", "text": self.text_for(Provider::Codex), "text_elements": [] });
        images.chain([text]).collect()
    }

    pub(crate) fn for_opencode(&self) -> Result<Value> {
        let mut parts = vec![json!({ "type": "text", "text": self.text_for(Provider::OpenCode) })];
        for a in self.native(Provider::OpenCode) {
            let url = format!("data:{};base64,{}", a.mime, base64(&read(a)?));
            parts.push(json!({ "type": "file", "mime": a.mime, "filename": a.name, "url": url }));
        }
        Ok(parts.into())
    }
}

fn read(a: &Attachment) -> Result<Vec<u8>> {
    fs::read(&a.path).with_context(|| format!("O anexo {} não está mais no disco", a.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vesta_contract::attachments::AttachmentKind;

    #[test]
    fn an_image_goes_native_and_a_missing_file_says_which() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tela.png");
        fs::write(&path, b"png").unwrap();
        let image = Attachment {
            name: "tela.png".into(),
            kind: AttachmentKind::Image,
            mime: "image/png".into(),
            size: 3,
            path: path.to_string_lossy().into(),
            ..Default::default()
        };
        let prompt = Prompt { before: "contexto".into(), text: "veja".into(), attachments: vec![image] };
        assert!(prompt.text_for(Provider::Claude).starts_with("contexto\n\nveja\n\n"));
        assert_eq!(prompt.for_claude().unwrap()[0]["source"]["data"], "cG5n");
        assert_eq!(prompt.for_codex()[0]["type"], "localImage");
        assert_eq!(prompt.for_opencode().unwrap()[1]["url"], "data:image/png;base64,cG5n");
        fs::remove_file(path).unwrap();
        assert!(prompt.for_claude().unwrap_err().to_string().contains("tela.png"));
        assert_eq!(Prompt::from("oi").for_claude().unwrap(), "oi");
    }
}
