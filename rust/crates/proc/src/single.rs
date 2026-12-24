//! Uma janela só por pasta de dados: abrir o VeSTA de novo chama a que já existe.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
};

use anyhow::Result;
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE},
        System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject},
    },
    core::HSTRING,
};

/// O direito de ser o único. O evento do Windows some junto com o processo, até quando ele cai.
pub struct Single(HANDLE);

// SAFETY: um HANDLE de evento pode ser usado de qualquer thread; o Windows sincroniza as chamadas.
unsafe impl Send for Single {}

impl Single {
    /// `None`: já existe um VeSTA com estes dados, e ele acabou de ser chamado.
    pub fn claim(data: &Path) -> Result<Option<Self>> {
        let mut hash = DefaultHasher::new();
        data.to_string_lossy().to_lowercase().replace('/', "\\").hash(&mut hash);
        let name = HSTRING::from(format!("Local\\VeSTA-{:x}", hash.finish()));
        // SAFETY: `name` vive durante a chamada; o handle criado é fechado no Drop.
        unsafe {
            let event = Self(CreateEventW(None, false, false, &name)?);
            if GetLastError() == ERROR_ALREADY_EXISTS {
                SetEvent(event.0)?;
                return Ok(None);
            }
            Ok(Some(event))
        }
    }

    /// Avisa cada vez que a pessoa tenta abrir outro. A thread só acorda nessa hora.
    pub fn on_call(self, call: impl Fn() + Send + 'static) {
        std::thread::spawn(move || {
            let single = self;
            // SAFETY: `single` mantém o handle aberto enquanto a thread espera.
            while unsafe { WaitForSingleObject(single.0, INFINITE) }.0 == 0 {
                call();
            }
        });
    }
}

impl Drop for Single {
    fn drop(&mut self) {
        // SAFETY: o handle é nosso e não é usado depois daqui.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_one_calls_the_first() {
        let dir = std::env::temp_dir().join(format!("vesta-single-{}", std::process::id()));
        let first = Single::claim(&dir).unwrap().unwrap();
        let (called, calls) = std::sync::mpsc::channel();
        first.on_call(move || called.send(()).unwrap());
        assert!(Single::claim(&dir).unwrap().is_none());
        calls.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    }
}
