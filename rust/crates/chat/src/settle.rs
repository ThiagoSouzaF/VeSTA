//! O fim de uma resposta: nada fica marcado como "rodando" depois dela.

use vesta_ai::BackgroundTask;
use vesta_contract::{
    chat::{Activity, Message, TaskStatus, TurnStatus},
    now,
};

/// Fecha a resposta com `status`. As tarefas em `tracked` continuam rodando porque o processo ainda as acompanha.
pub fn message(message: &mut Message, status: TurnStatus, tracked: &[BackgroundTask]) {
    let end = match status {
        TurnStatus::Cancelled => TaskStatus::Stopped,
        TurnStatus::Error => TaskStatus::Error,
        _ => TaskStatus::Done,
    };
    message.status = status;
    message.ended_at = Some(now());
    for activity in &mut message.activities {
        let outlives = end == TaskStatus::Done && activity.background && activity.task_id.is_some();
        if !outlives {
            close(activity, end);
        } else if activity.status == TaskStatus::Running {
            activity.detached = !tracked.iter().any(|t| Some(&t.task_id) == activity.task_id.as_ref());
        }
    }
    for subagent in &mut message.subagents {
        if subagent.status == TaskStatus::Running {
            subagent.status = end;
            subagent.ended_at = Some(now());
        }
        subagent.steps.iter_mut().for_each(|step| close(step, end));
    }
}

/// Ninguém mais acompanha as tarefas desta resposta. Devolve se algo mudou.
pub fn detach(message: &mut Message) -> bool {
    let mut changed = false;
    for activity in &mut message.activities {
        if activity.status == TaskStatus::Running && activity.background && !activity.detached {
            activity.detached = true;
            changed = true;
        }
    }
    changed
}

fn close(activity: &mut Activity, status: TaskStatus) {
    if activity.status == TaskStatus::Running {
        activity.status = status;
        activity.ended_at = Some(now());
    }
}
