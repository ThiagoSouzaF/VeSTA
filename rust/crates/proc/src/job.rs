use anyhow::{Context, Result};
use tokio::process::Child;
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
        TerminateJobObject,
    },
};

/// Um processo e tudo o que ele iniciar depois. Encerra só esse grupo, nunca pelo nome.
///
/// Soltar um [`Job::of`] não encerra nada: o que a IA deixou rodando de propósito (um servidor, por exemplo) continua.
pub struct Job(HANDLE);

// SAFETY: um HANDLE de job pode ser usado de qualquer thread; o Windows sincroniza as chamadas.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    pub fn of(child: &Child) -> Result<Self> {
        let process = child.raw_handle().context("O processo já terminou")?;
        // SAFETY: `process` pertence a `child`, vivo durante a chamada; o job criado é fechado no Drop.
        unsafe {
            let job = Self(CreateJobObjectW(None, None)?);
            AssignProcessToJobObject(job.0, HANDLE(process))?;
            Ok(job)
        }
    }

    /// Um grupo que não sobrevive ao VeSTA: o Windows o encerra até quando o app cai ou é morto.
    pub fn tied(child: &Child) -> Result<Self> {
        let job = Self::of(child)?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `limits` vive durante a chamada e o tamanho informado é o dele.
        unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )?;
        }
        Ok(job)
    }

    pub fn kill(&self) {
        // SAFETY: o handle vale enquanto `self` existir. Falha só se o grupo já terminou.
        let _ = unsafe { TerminateJobObject(self.0, 1) };
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: o handle é nosso e não é usado depois daqui.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_tied_process_ends_when_the_job_is_gone() {
        let mut child = crate::command("ping").args(["-n", "60", "127.0.0.1"]).spawn().unwrap();
        drop(Job::tied(&child).unwrap());
        tokio::time::timeout(std::time::Duration::from_secs(5), child.wait()).await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn kill_ends_the_whole_group() {
        // O cmd abre um ping que duraria um minuto; encerrar o grupo termina os dois na hora.
        let mut child = crate::command("cmd").args(["/c", "ping -n 60 127.0.0.1"]).spawn().unwrap();
        let mut out = child.stdout.take().unwrap();
        let job = Job::of(&child).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        job.kill();
        assert!(!child.wait().await.unwrap().success());
        // A saída só fecha quando o ping, que a herdou, também termina.
        let mut rest = Vec::new();
        let closed = tokio::io::AsyncReadExt::read_to_end(&mut out, &mut rest);
        tokio::time::timeout(std::time::Duration::from_secs(5), closed).await.unwrap().unwrap();
    }
}
