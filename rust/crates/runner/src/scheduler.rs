//! O Agendador de Tarefas do Windows: uma tarefa por agent em `\VeSTA\`, registrada por XML para que os argumentos,
//! "rodar assim que possível" e "continuar na bateria" fiquem exatos.

use std::{fs, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Local, NaiveTime};
use futures::future::{BoxFuture, FutureExt};
use vesta_contract::agents::{Schedule, ScheduleKind};

/// Roda o `schtasks` com estes argumentos. Nos testes é um agendador de mentira.
pub type Schtasks = Arc<dyn Fn(Vec<String>) -> BoxFuture<'static, Result<()>> + Send + Sync>;

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

pub fn schtasks() -> Schtasks {
    Arc::new(|args| {
        async move {
            let child = vesta_proc::command("schtasks").args(args).kill_on_drop(true).output();
            let output = tokio::time::timeout(Duration::from_secs(30), child)
                .await
                .context("O Agendador de Tarefas não respondeu")??;
            if !output.status.success() {
                bail!("Agendador de Tarefas: {}", String::from_utf8_lossy(&output.stderr).trim());
            }
            Ok(())
        }
        .boxed()
    })
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// O Windows quer uma linha de comando: aspas em quem tem espaço ou aspas.
fn quote(arg: &str) -> String {
    if arg.is_empty() || arg.contains(|c: char| c.is_whitespace() || c == '"') {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        arg.to_owned()
    }
}

/// Hora local sem fuso: o Agendador a lê como a hora do computador.
fn local(t: DateTime<Local>) -> String {
    t.format("%Y-%m-%dT%H:%M:00").to_string()
}

/// Os gatilhos da agenda; `None` quando só roda a pedido.
fn triggers(schedule: &Schedule, now: DateTime<Local>) -> Option<String> {
    if schedule.kind == ScheduleKind::Interval {
        let hours = schedule.hours.max(1);
        let start = local(now + chrono::Duration::hours(hours.into()));
        return Some(format!(
            "<TimeTrigger><StartBoundary>{start}</StartBoundary><Repetition><Interval>PT{hours}H</Interval></Repetition><Enabled>true</Enabled></TimeTrigger>"
        ));
    }
    let days: Vec<u8> = match schedule.kind {
        ScheduleKind::Daily => Vec::new(),
        ScheduleKind::Weekdays => (1..=5).collect(),
        ScheduleKind::Weekly => schedule.days.iter().copied().filter(|d| *d <= 6).collect(),
        _ => return None,
    };
    let time = NaiveTime::parse_from_str(&schedule.time, "%H:%M")
        .unwrap_or_else(|_| NaiveTime::from_hms_opt(8, 30, 0).expect("hora fixa"));
    let start = format!("{}T{}:00", now.format("%Y-%m-%d"), time.format("%H:%M"));
    let by = if schedule.kind == ScheduleKind::Daily {
        "<ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay>".to_owned()
    } else if days.is_empty() {
        return None;
    } else {
        let days: String = days.iter().map(|d| format!("<{} />", DAYS[usize::from(*d)])).collect();
        format!(
            "<ScheduleByWeek><DaysOfWeek>{days}</DaysOfWeek><WeeksInterval>1</WeeksInterval></ScheduleByWeek>"
        )
    };
    Some(format!(
        "<CalendarTrigger><StartBoundary>{start}</StartBoundary><Enabled>true</Enabled>{by}</CalendarTrigger>"
    ))
}

pub struct Task<'a> {
    pub name: &'a str,
    pub schedule: &'a Schedule,
    /// Um horário perdido com o computador desligado roda assim que der.
    pub catch_up: bool,
    pub command: &'a str,
    pub args: &'a [String],
}

/// Roda como a pessoa (só com ela logada, sem guardar senha), uma execução por vez, no máximo duas horas, também na
/// bateria.
pub fn task_xml(task: &Task, now: DateTime<Local>) -> Option<String> {
    let triggers = triggers(task.schedule, now)?;
    let description = escape(&format!("Agent do VeSTA: {}", task.name));
    let command = escape(task.command);
    let args = escape(&task.args.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" "));
    let catch_up = task.catch_up;
    Some(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n\
         <Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\
         <RegistrationInfo><Description>{description}</Description></RegistrationInfo>\
         <Triggers>{triggers}</Triggers>\
         <Principals><Principal id=\"Author\"><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>\
         <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\
         <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\
         <StartWhenAvailable>{catch_up}</StartWhenAvailable><ExecutionTimeLimit>PT2H</ExecutionTimeLimit><Enabled>true</Enabled></Settings>\
         <Actions Context=\"Author\"><Exec><Command>{command}</Command><Arguments>{args}</Arguments></Exec></Actions></Task>"
    ))
}

/// Troca a tarefa `name` pelo XML. O `schtasks` quer um arquivo em UTF-16.
pub async fn create(run: &Schtasks, name: &str, xml: &str) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("tarefa.xml");
    let utf16: Vec<u8> =
        "\u{feff}".encode_utf16().chain(xml.encode_utf16()).flat_map(u16::to_le_bytes).collect();
    fs::write(&file, utf16)?;
    let file = file.to_string_lossy().into_owned();
    run(["/create", "/tn", name, "/xml", &file, "/f"].map(String::from).to_vec()).await
}

pub async fn delete(run: &Schtasks, name: &str) {
    // A tarefa pode nunca ter existido.
    let _ = run(["/delete", "/tn", name, "/f"].map(String::from).to_vec()).await;
}
