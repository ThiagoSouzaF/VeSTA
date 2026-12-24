//! A resposta negativa ao celular: código HTTP e uma frase que pode ser mostrada a ele.

use vesta_contract::redact::redact;

#[derive(Debug)]
pub struct Refusal {
    pub status: u16,
    pub message: String,
}

impl Refusal {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status, message: message.into() }
    }
}

/// Erros dos serviços têm mensagem para a pessoa, mas podem citar caminhos e segredos: saem limpos, e o original
/// fica no registro local.
impl From<anyhow::Error> for Refusal {
    fn from(error: anyhow::Error) -> Self {
        log(&format!("pedido do celular falhou: {error:#}"));
        Self::new(422, clean(&error.to_string()))
    }
}

pub fn log(text: &str) {
    eprintln!("[remote] {}", redact(text));
}

/// Tira segredos e caminhos de disco (`C:\...`, `\\servidor\...`) de um texto que vai para o celular.
pub fn clean(text: &str) -> String {
    let text = redact(text);
    let chars: Vec<char> = text.chars().collect();
    let starts_path = |i: usize| {
        let drive = chars[i].is_ascii_alphabetic()
            && chars.get(i + 1) == Some(&':')
            && matches!(chars.get(i + 2), Some('\\' | '/'))
            && (i == 0 || !chars[i - 1].is_alphanumeric());
        drive || (chars[i] == '\\' && chars.get(i + 1) == Some(&'\\'))
    };
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if !starts_path(i) {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        out.push_str("[caminho]");
        // Nomes de pasta têm espaços: o caminho vai até aspas ou o fim da linha.
        while i < chars.len() && !matches!(chars[i], '"' | '\'' | '\n') {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn paths_and_secrets_never_reach_the_phone() {
        assert_eq!(clean(r#"Não abriu "C:\Users\Ana Maria\x.db" agora"#), r#"Não abriu "[caminho]" agora"#);
        assert_eq!(clean(r"Falta \\nas\fotos"), "Falta [caminho]");
        assert_eq!(clean("token=abc123"), "token=[removido]");
        assert_eq!(clean("Veja https://tailscale.com"), "Veja https://tailscale.com");
    }
}
