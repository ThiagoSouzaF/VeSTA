//! A proteção por senha, no mesmo formato do app Electron: AES-256-GCM com chave derivada por scrypt.
//!
//! `arquivo = VESTAENC1 | sal (16) | iv (12) | marca de autenticação (16) | texto cifrado`
//!
//! O GCM é montado aqui (AES em contador + GHASH) para o arquivo passar em fluxo. Ao abrir, a marca é conferida antes:
//! nada de um arquivo alterado ou de uma senha errada é decifrado.

use std::{
    fmt,
    io::{Read, Seek, SeekFrom, Write},
};

use aes::{
    Aes256,
    cipher::{BlockEncrypt, KeyInit, KeyIvInit, StreamCipher},
};
use anyhow::{Result, anyhow, bail};
use ghash::{GHash, universal_hash::UniversalHash};

pub const MAGIC: &[u8; 9] = b"VESTAENC1";
pub const MIN_PASSWORD: usize = 8;
const HEADER: u64 = 9 + 16 + 12 + 16;
const CHUNK: usize = 64 * 1024;

#[derive(Debug, PartialEq)]
pub enum PasswordError {
    Needed,
    Wrong,
}

impl fmt::Display for PasswordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Needed => "Este backup está protegido por senha",
            Self::Wrong => "Senha incorreta (ou o arquivo foi alterado)",
        })
    }
}

impl std::error::Error for PasswordError {}

pub fn check_password(password: &str) -> Result<()> {
    if password.chars().count() < MIN_PASSWORD {
        bail!("A senha do backup precisa de pelo menos {MIN_PASSWORD} caracteres");
    }
    Ok(())
}

struct Gcm {
    stream: ctr::Ctr32BE<Aes256>,
    hash: GHash,
    mask: [u8; 16],
    length: u64,
}

impl Gcm {
    fn new(password: &str, salt: &[u8], iv: &[u8]) -> Result<Self> {
        use unicode_normalization::UnicodeNormalization;
        let password: String = password.nfc().collect();
        let params = scrypt::Params::new(15, 8, 1, 32).map_err(|e| anyhow!("scrypt: {e}"))?;
        let mut key = [0u8; 32];
        scrypt::scrypt(password.as_bytes(), salt, &params, &mut key).map_err(|e| anyhow!("scrypt: {e}"))?;
        let aes = Aes256::new(&key.into());
        let mut h = [0u8; 16].into();
        aes.encrypt_block(&mut h);
        let mut counter = [0u8; 16];
        counter[..12].copy_from_slice(iv);
        counter[15] = 1;
        let mut mask = counter.into();
        aes.encrypt_block(&mut mask);
        counter[15] = 2;
        Ok(Self {
            stream: ctr::Ctr32BE::<Aes256>::new(&key.into(), &counter.into()),
            hash: GHash::new(&h),
            mask: mask.into(),
            length: 0,
        })
    }

    /// Só o último pedaço pode não ser múltiplo de 16 bytes.
    fn absorb(&mut self, ciphertext: &[u8]) {
        self.hash.update_padded(ciphertext);
        self.length += ciphertext.len() as u64;
    }

    fn tag(&self) -> [u8; 16] {
        let mut hash = self.hash.clone();
        let mut lengths = [0u8; 16];
        lengths[8..].copy_from_slice(&(self.length * 8).to_be_bytes());
        hash.update(&[lengths.into()]);
        let mut tag: [u8; 16] = hash.finalize().into();
        tag.iter_mut().zip(self.mask).for_each(|(t, m)| *t ^= m);
        tag
    }
}

/// Lê até encher `buffer` ou o arquivo acabar.
fn fill(input: &mut impl Read, buffer: &mut [u8]) -> Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match input.read(&mut buffer[filled..])? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(filled)
}

fn chunks(input: &mut impl Read, mut each: impl FnMut(&mut [u8]) -> Result<()>) -> Result<()> {
    let mut buffer = vec![0u8; CHUNK];
    loop {
        let n = fill(input, &mut buffer)?;
        each(&mut buffer[..n])?;
        if n < CHUNK {
            return Ok(());
        }
    }
}

pub fn encrypt(input: &mut impl Read, output: &mut (impl Write + Seek), password: &str) -> Result<()> {
    check_password(password)?;
    let mut random = [0u8; 28];
    getrandom::fill(&mut random).map_err(|e| anyhow!("Sem números aleatórios: {e}"))?;
    let (salt, iv) = random.split_at(16);
    let mut gcm = Gcm::new(password, salt, iv)?;
    output.write_all(MAGIC)?;
    output.write_all(&random)?;
    output.write_all(&[0; 16])?;
    chunks(input, |data| {
        gcm.stream.apply_keystream(data);
        gcm.absorb(data);
        Ok(output.write_all(data)?)
    })?;
    output.seek(SeekFrom::Start(HEADER - 16))?;
    output.write_all(&gcm.tag())?;
    Ok(())
}

/// `input` está no começo de um arquivo que começa com [`MAGIC`].
pub fn decrypt(input: &mut (impl Read + Seek), output: &mut impl Write, password: &str) -> Result<()> {
    let mut header = [0u8; HEADER as usize];
    if fill(input, &mut header)? < header.len() {
        bail!(PasswordError::Wrong);
    }
    let (salt, iv, tag) = (&header[9..25], &header[25..37], &header[37..]);
    let mut check = Gcm::new(password, salt, iv)?;
    chunks(input, |data| {
        check.absorb(data);
        Ok(())
    })?;
    if check.tag() != tag {
        bail!(PasswordError::Wrong);
    }
    input.seek(SeekFrom::Start(HEADER))?;
    let mut gcm = Gcm::new(password, salt, iv)?;
    chunks(input, |data| {
        gcm.absorb(data);
        gcm.stream.apply_keystream(data);
        Ok(output.write_all(data)?)
    })?;
    if gcm.tag() != tag {
        bail!(PasswordError::Wrong);
    }
    Ok(())
}
