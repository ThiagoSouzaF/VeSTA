//! Abrir um arquivo no programa do Windows.

use std::path::Path;

use anyhow::{Result, bail};
use windows::{
    Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    core::{HSTRING, PCWSTR, w},
};

/// Textos e códigos vão para o Bloco de Notas: o programa padrão de um `.bat`, `.js` ou `.ps1` pode executá-lo.
pub fn open(file: &Path) -> Result<()> {
    let ext = vesta_contract::attachments::ext_of(&file.to_string_lossy());
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "pdf" | "docx" | "xlsx" | "pptx") {
        vesta_proc::command("notepad.exe").arg(file).stdout(std::process::Stdio::null()).spawn()?;
        return Ok(());
    }
    launch(file)
}

/// Abre no programa padrão do Windows, seja o que for: só para o que o próprio VeSTA gravou ou já conferiu.
pub fn launch(file: &Path) -> Result<()> {
    let target = HSTRING::from(file.as_os_str());
    // SAFETY: os textos vivem durante a chamada; não há janela dona nem parâmetros.
    let code =
        unsafe { ShellExecuteW(None, w!("open"), &target, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    // Valores até 32 são códigos de erro.
    if code.0 as usize <= 32 {
        bail!("Não foi possível abrir o arquivo");
    }
    Ok(())
}
