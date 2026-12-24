//! A IA no terminal dela: para entrar na conta ou continuar uma conversa fora do VeSTA.

use anyhow::{Context, Result};
use vesta_contract::ai::{Effort, Mode, Provider};

use crate::{
    command::{drael, opencode_env},
    locate::locate,
    session::Turn,
};

/// Abre um terminal com a IA do turno, na pasta, na sessão e com o acesso dele. O pedido (`prompt`) não vai.
pub fn terminal(turn: &Turn) -> Result<()> {
    let name = turn.provider.name();
    let exe =
        locate(turn.provider).with_context(|| format!("Instale ou configure {name} na tela Conexões"))?;
    let mut shell = vesta_proc::console("powershell.exe");
    shell.args(["-NoLogo", "-NoExit", "-Command", &script(turn, &exe.to_string_lossy())]);
    shell.envs(turn.env.iter().cloned());
    match turn.provider {
        Provider::OpenCode => shell.envs(opencode_env(turn)),
        Provider::Drael => shell.envs(drael::key().map(|key| ("DRAEL_KEY", key))),
        _ => &mut shell,
    };
    shell.spawn().context("Não deu para abrir o terminal")?;
    Ok(())
}

fn script(turn: &Turn, exe: &str) -> String {
    let args: Vec<String> = args(turn, exe).iter().map(|arg| quote(arg)).collect();
    format!(
        "Set-Location -LiteralPath {}; & {} {}",
        quote(&turn.cwd.to_string_lossy()),
        quote(exe),
        args.join(" ")
    )
}

/// O PowerShell também fecha uma string simples com as aspas curvas.
fn quote(text: &str) -> String {
    let mut out = String::from("'");
    for c in text.chars() {
        out.push(c);
        if matches!(c, '\'' | '\u{2018}'..='\u{201b}') {
            out.push(c);
        }
    }
    out + "'"
}

fn args(turn: &Turn, exe: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut add = |parts: &[&str]| args.extend(parts.iter().map(|p| p.to_string()));
    let session = turn.session.as_deref();
    match (turn.provider, session) {
        (Provider::Claude, Some(id)) => add(&["--resume", id]),
        (Provider::Codex, Some(id)) => add(&["resume", id]),
        (Provider::OpenCode, Some(id)) => add(&["--session", id]),
        (Provider::Drael, _) => add(&[&drael::script(exe)]),
        _ => {}
    }
    if !turn.model.is_empty() && turn.provider != Provider::Drael {
        add(&["--model", &turn.model]);
    }
    if let (Provider::Claude, Some(effort)) = (turn.provider, turn.effort) {
        add(&["--effort", Effort::id(effort)]);
    }
    add(access(turn.provider, turn.mode));
    args
}

fn access(provider: Provider, mode: Mode) -> &'static [&'static str] {
    match (provider, mode) {
        (Provider::Claude, Mode::Edit) => &["--permission-mode", "bypassPermissions"],
        (Provider::Claude, Mode::Read) => &["--permission-mode", "plan"],
        (Provider::Claude, Mode::Ask) => &[],
        (Provider::Codex, Mode::Edit) => &["--sandbox", "danger-full-access", "--ask-for-approval", "never"],
        (Provider::Codex, Mode::Read) => &["--sandbox", "read-only", "--ask-for-approval", "never"],
        (Provider::Codex, Mode::Ask) => &["--sandbox", "read-only", "--ask-for-approval", "on-request"],
        (Provider::Drael, Mode::Edit) => &["--mode", "bypass"],
        (Provider::Drael, Mode::Read) => &["--mode", "plan"],
        (Provider::OpenCode, Mode::Read) => &["--agent", "plan"],
        // O resto das permissões do OpenCode vai pelo ambiente.
        (Provider::Drael | Provider::OpenCode, _) => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_terminal_resumes_the_session_with_the_same_access() {
        let turn = |provider| Turn {
            provider,
            cwd: r"C:\d'água".into(),
            model: "m".into(),
            mode: Mode::Read,
            effort: Some(Effort::High),
            session: Some("s1".into()),
            ..Default::default()
        };
        assert_eq!(
            script(&turn(Provider::Claude), "claude.exe"),
            r"Set-Location -LiteralPath 'C:\d''água'; & 'claude.exe' '--resume' 's1' '--model' 'm' '--effort' 'high' '--permission-mode' 'plan'"
        );
        let codex = args(&turn(Provider::Codex), "codex.exe").join(" ");
        assert_eq!(codex, "resume s1 --model m --sandbox read-only --ask-for-approval never");
        let drael = args(&turn(Provider::Drael), r"C:\drael\bin\node.exe").join(" ");
        assert_eq!(drael, r"C:\drael\drael.js --mode plan");
    }
}
