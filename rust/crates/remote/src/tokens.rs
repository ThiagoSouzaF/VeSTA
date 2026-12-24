//! Códigos de pareamento (uso único, curta duração) e tokens de aparelho (só o SHA-256 é guardado).

use std::collections::VecDeque;

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use vesta_contract::attachments::base64;

const CODE_BYTES: usize = 18; // 144 bits
const TOKEN_BYTES: usize = 32; // 256 bits
pub const CODE_TTL_MS: i64 = 5 * 60 * 1000;
const MAX_OPEN_CODES: usize = 5;

/// Bytes do gerador do Windows, no alfabeto de URL.
fn random(bytes: usize) -> String {
    let mut data = vec![0; bytes];
    getrandom::fill(&mut data).expect("o Windows sempre entrega bytes aleatórios");
    base64(&data).trim_end_matches('=').replace('+', "-").replace('/', "_")
}

pub fn new_token() -> String {
    random(TOKEN_BYTES)
}

pub fn hash(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Compara dois hashes sem que o tempo dependa de onde eles diferem.
pub fn same(a: &str, b: &str) -> bool {
    !a.is_empty() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

/// Os códigos abertos vivem só na memória, como hash.
#[derive(Default)]
pub struct Codes(VecDeque<(String, i64)>);

impl Codes {
    /// Devolve o código e até quando ele vale.
    pub fn create(&mut self, now: i64) -> (String, i64) {
        self.0.retain(|(_, until)| *until > now);
        while self.0.len() >= MAX_OPEN_CODES {
            self.0.pop_front();
        }
        let (code, until) = (random(CODE_BYTES), now + CODE_TTL_MS);
        self.0.push_back((hash(&code), until));
        (code, until)
    }

    /// Gasta o código. Percorre todos, para o tempo não dizer qual bateu.
    pub fn redeem(&mut self, code: &str, now: i64) -> bool {
        self.0.retain(|(_, until)| *until > now);
        let wanted = hash(code);
        let mut found = None;
        for (i, (known, _)) in self.0.iter().enumerate() {
            if same(known, &wanted) {
                found = Some(i);
            }
        }
        found.and_then(|i| self.0.remove(i)).is_some()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pairing_code_works_once_and_expires() {
        let mut codes = Codes::default();
        let (code, until) = codes.create(0);
        assert!(code.len() >= 24 && until == CODE_TTL_MS);
        assert!(!codes.redeem("outro-codigo", 1));
        assert!(codes.redeem(&code, 1));
        assert!(!codes.redeem(&code, 1), "uso único");
        let (late, _) = codes.create(0);
        assert!(!codes.redeem(&late, CODE_TTL_MS));
    }

    #[test]
    fn only_a_few_codes_stay_open() {
        let mut codes = Codes::default();
        let (first, _) = codes.create(0);
        for _ in 0..MAX_OPEN_CODES {
            codes.create(0);
        }
        assert!(!codes.redeem(&first, 1));
    }
}
