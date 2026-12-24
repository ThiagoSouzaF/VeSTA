//! Os processos que o VeSTA inicia e os segredos que ele guarda. É o único lugar com chamadas diretas ao Windows.

mod job;
pub mod secret;
mod single;

use std::{ffi::OsStr, process::Stdio};

pub use job::Job;
pub use single::Single;
use tokio::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

/// O que desliga a telemetria dos programas que o VeSTA abre. Cada item foi conferido no programa ou na documentação.
const PRIVATE_ENV: [(&str, &str); 9] = [
    ("DO_NOT_TRACK", "1"),
    // Claude Code: uso, relatórios de erro, /bug e outras chamadas não essenciais.
    ("DISABLE_TELEMETRY", "1"),
    ("DISABLE_ERROR_REPORTING", "1"),
    ("DISABLE_BUG_COMMAND", "1"),
    ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
    ("CLAUDE_CODE_ENABLE_TELEMETRY", "0"),
    // OpenCode: sem atualização própria e sem links públicos das sessões.
    ("OPENCODE_DISABLE_AUTOUPDATE", "1"),
    ("OPENCODE_DISABLE_SHARE", "1"),
    // Qualquer OpenTelemetry embutido.
    ("OTEL_SDK_DISABLED", "true"),
];

/// Um programa na janela de terminal dele, para a pessoa usar. Também sem telemetria.
pub fn console(exe: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(exe);
    command.envs(PRIVATE_ENV).creation_flags(CREATE_NEW_CONSOLE);
    command
}

/// Um programa sem janela, sem telemetria e com a saída ligada ao VeSTA. O ambiente da pessoa não religa a telemetria.
pub fn command(exe: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(exe);
    command
        .envs(PRIVATE_ENV)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    command
}
