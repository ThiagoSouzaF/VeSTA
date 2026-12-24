//! Segredos protegidos pelo DPAPI: só o mesmo usuário do Windows, neste computador, consegue abrir.

use anyhow::{Context, Result};
use windows::Win32::{
    Foundation::{HLOCAL, LocalFree},
    Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptProtectData, CryptUnprotectData},
};

pub fn protect(plain: &[u8]) -> Result<Vec<u8>> {
    // SAFETY: a entrada vive durante a chamada; a saída é copiada e devolvida ao Windows em `run`.
    run(plain, |input, output| unsafe { CryptProtectData(input, None, None, None, None, 0, output) })
        .context("Não deu para proteger o segredo")
}

pub fn unprotect(sealed: &[u8]) -> Result<Vec<u8>> {
    // SAFETY: como em `protect`.
    run(sealed, |input, output| unsafe { CryptUnprotectData(input, None, None, None, None, 0, output) })
        .context("Este segredo não pode ser aberto por este usuário do Windows")
}

fn run(
    data: &[u8],
    call: impl FnOnce(*const CRYPT_INTEGER_BLOB, *mut CRYPT_INTEGER_BLOB) -> windows::core::Result<()>,
) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: u32::try_from(data.len())?, pbData: data.as_ptr().cast_mut() };
    let mut output = CRYPT_INTEGER_BLOB::default();
    call(&input, &mut output)?;
    // SAFETY: em caso de sucesso o Windows devolve `cbData` bytes em `pbData`, que nos cabe liberar com LocalFree.
    unsafe {
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(output.pbData.cast())));
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_secret_opens_again_and_tampering_is_refused() {
        let mut sealed = super::protect(b"segredo").unwrap();
        assert!(!sealed.windows(7).any(|w| w == b"segredo"));
        assert_eq!(super::unprotect(&sealed).unwrap(), b"segredo");
        let last = sealed.len() - 1;
        sealed[last] ^= 1;
        assert!(super::unprotect(&sealed).is_err());
    }
}
