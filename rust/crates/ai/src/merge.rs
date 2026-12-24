//! Junta as mudanças parciais dos parsers: o serviço de chat recebe cada atividade e subagente por inteiro.

use vesta_contract::chat::{Activity, Subagent, TaskStatus};

use crate::parser::{ActivityPatch, SubagentPatch};

const MAX_ACTIVITIES: usize = 400;
const MAX_STEPS: usize = 200;

#[derive(Default)]
pub(crate) struct Merger {
    activities: Vec<Activity>,
    subagents: Vec<Subagent>,
}

/// Tira as terminadas mais antigas além de `max` (as que estão rodando ficam). Devolve quantas saíram.
fn cap<T>(list: &mut Vec<T>, max: usize, running: impl Fn(&T) -> bool) -> u32 {
    let mut excess = list.len().saturating_sub(max);
    let before = list.len();
    list.retain(|item| {
        let drop = excess > 0 && !running(item);
        excess -= usize::from(drop);
        !drop
    });
    (before - list.len()) as u32
}

fn apply(activity: &mut Activity, patch: ActivityPatch, now: i64) {
    let set = |field: &mut Option<String>, value: Option<String>| {
        if value.is_some() {
            *field = value;
        }
    };
    set(&mut activity.kind, patch.kind);
    set(&mut activity.title, patch.title);
    set(&mut activity.detail, patch.detail.filter(|d| !d.is_empty()));
    set(&mut activity.result, patch.result);
    set(&mut activity.task_id, patch.task_id);
    if let Some(label) = patch.label {
        activity.label = label;
    }
    if let Some(status) = patch.status {
        activity.status = status;
    }
    activity.background |= patch.background;
    activity.ended_at = patch.ended_at.or(activity.ended_at);
    activity.ended_at = match activity.status {
        TaskStatus::Running => None,
        _ => activity.ended_at.or(Some(now)),
    };
}

fn upsert(list: &mut Vec<Activity>, patch: ActivityPatch, now: i64) -> Activity {
    let found = patch.id.as_ref().and_then(|id| list.iter().position(|a| a.id.as_ref() == Some(id)));
    let index = found.unwrap_or_else(|| {
        list.push(Activity { id: patch.id.clone(), started_at: Some(now), ..Default::default() });
        list.len() - 1
    });
    apply(&mut list[index], patch, now);
    list[index].clone()
}

impl Merger {
    pub fn activity(&mut self, patch: ActivityPatch, now: i64) -> Activity {
        let activity = upsert(&mut self.activities, patch, now);
        cap(&mut self.activities, MAX_ACTIVITIES, |a| a.status == TaskStatus::Running);
        activity
    }

    pub fn subagent(&mut self, patch: SubagentPatch, now: i64) -> Subagent {
        let found = self.subagents.iter().position(|s| s.tool_use_id == patch.id);
        let index = found.unwrap_or_else(|| {
            self.subagents.push(Subagent {
                tool_use_id: patch.id.clone(),
                status: TaskStatus::Running,
                started_at: now,
                ..Default::default()
            });
            self.subagents.len() - 1
        });
        let sub = &mut self.subagents[index];
        let set = |field: &mut String, value: Option<String>| {
            if let Some(value) = value {
                *field = value;
            }
        };
        set(&mut sub.label, patch.label);
        set(&mut sub.subagent_type, patch.subagent_type);
        set(&mut sub.prompt, patch.prompt);
        set(&mut sub.result, patch.result);
        if let Some(status) = patch.status {
            sub.status = status;
        }
        if let Some(id) = patch.task_id {
            sub.extra.insert("taskId".into(), id.into());
        }
        if let Some(stats) = patch.stats {
            sub.extra.insert("stats".into(), stats);
        }
        sub.background |= patch.background;
        if let Some(step) = patch.step {
            upsert(&mut sub.steps, step, now);
            sub.steps_dropped += cap(&mut sub.steps, MAX_STEPS, |a| a.status == TaskStatus::Running);
        }
        sub.ended_at = match sub.status {
            TaskStatus::Running => None,
            _ => patch.ended_at.or(sub.ended_at).or(Some(now)),
        };
        sub.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(id: &str, status: TaskStatus) -> ActivityPatch {
        ActivityPatch { id: Some(id.into()), status: Some(status), ..Default::default() }
    }

    #[test]
    fn updates_keep_what_they_do_not_bring_and_stamp_times() {
        let mut merger = Merger::default();
        let start = ActivityPatch { label: Some("L".into()), ..patch("a", TaskStatus::Running) };
        assert_eq!(merger.activity(start, 100).ended_at, None);
        let done = merger.activity(patch("a", TaskStatus::Done), 180);
        assert_eq!((done.label.as_str(), done.started_at, done.ended_at), ("L", Some(100), Some(180)));
        assert_eq!(merger.activity(patch("a", TaskStatus::Running), 200).ended_at, None);
    }

    #[test]
    fn old_finished_steps_are_folded_and_running_ones_stay() {
        let mut merger = Merger::default();
        let step = |id: String, status| SubagentPatch {
            id: "s".into(),
            step: Some(patch(&id, status)),
            ..Default::default()
        };
        merger.subagent(step("viva".into(), TaskStatus::Running), 1);
        for i in 0..MAX_STEPS + 2 {
            merger.subagent(step(i.to_string(), TaskStatus::Done), 2);
        }
        let sub = merger.subagent(SubagentPatch { id: "s".into(), ..Default::default() }, 3);
        assert_eq!((sub.steps.len(), sub.steps_dropped), (MAX_STEPS, 3));
        assert_eq!(sub.steps[0].id.as_deref(), Some("viva"));
    }
}
