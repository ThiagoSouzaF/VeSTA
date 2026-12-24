//! Tira segredos do texto antes de ele ser gravado ou enviado a algum lugar.

use std::sync::LazyLock;

use regex::Regex;

static RULES: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
    [
        (r"(?-u:\b)(?:sk-|dk-|ghp_|github_pat_)[A-Za-z0-9_-]{16,}", "[chave removida]"),
        (r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----", "[chave removida]"),
        (r"eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}", "[token removido]"),
        (r"(?:AKIA|ASIA)[0-9A-Z]{16}", "[chave removida]"),
        (r"(?i)(Bearer\s+)[A-Za-z0-9_.~+/-]{12,}=*", "${1}[removido]"),
        (
            r"(?i)((?:api[_-]?key|authorization|password|passwd|senha|token|secret|client[_-]?secret)\s*[:=]\s*)[^\s,;]+",
            "${1}[removido]",
        ),
    ]
    .into_iter()
    .map(|(pattern, with)| (Regex::new(pattern).expect("padrão fixo e testado"), with))
    .collect()
});

pub fn redact(text: &str) -> String {
    RULES.iter().fold(text.to_owned(), |text, (rule, with)| rule.replace_all(&text, *with).into_owned())
}

#[cfg(test)]
mod tests {
    use super::redact;

    #[test]
    fn common_secrets_never_leave() {
        assert_eq!(redact("token=very-secret"), "token=[removido]");
        assert!(!redact("dk-01234567890123456789").contains("012345"));
        assert_eq!(redact("use ghp_abcdefghijklmnopqrstu agora"), "use [chave removida] agora");
        assert!(!redact("api_key=sk-abcdefghijklmnopqrstu").contains("sk-abc"));
        assert_eq!(redact("Authorization Bearer abcdefghijklmnop=="), "Authorization Bearer [removido]");
        assert_eq!(redact("AKIAABCDEFGHIJKLMNOP"), "[chave removida]");
        assert_eq!(redact("eyJabcdefghij.abcdefghij.abcdefghij"), "[token removido]");
        assert_eq!(
            redact("-----BEGIN RSA PRIVATE KEY-----\nabc\n-----END RSA PRIVATE KEY-----"),
            "[chave removida]"
        );
        assert_eq!(
            redact("uma frase comum sobre o risk-management"),
            "uma frase comum sobre o risk-management"
        );
    }
}
