use chrono::{Local, TimeZone};

use super::*;

/// Uma data local; 2026-12-23 é uma quarta-feira.
fn at(day: u32, hour: u32, minute: u32) -> i64 {
    Local.with_ymd_and_hms(2026, 12, day, hour, minute, 0).unwrap().timestamp_millis()
}

fn weekly(days: &[u8]) -> Schedule {
    Schedule { kind: ScheduleKind::Weekly, time: "08:30".into(), days: days.to_vec(), hours: 4 }
}

fn agent() -> Agent {
    let mut a = Agent::default();
    let input = AgentInput { name: "Bom dia".into(), prompt: "Resuma o dia".into(), ..Default::default() };
    a.apply(input, at(23, 9, 0)).unwrap();
    a
}

fn running(a: &mut Agent, id: &str, trigger: Trigger) {
    let chat_id = Some(format!("chat-{id}"));
    a.push_run(Run {
        id: id.into(),
        at: at(23, 9, 0),
        trigger,
        chat_id,
        status: RunStatus::Running,
        ..Default::default()
    });
}

fn end(reply: &str) -> End {
    End { outcome: outcome_of(reply), reply: reply.into(), check: None, stopped: false }
}

#[test]
fn the_schedule_finds_the_next_time_and_reads_well() {
    let daily = Schedule { kind: ScheduleKind::Daily, ..weekly(&[]) };
    assert_eq!(next_run(&daily, at(23, 8, 0)), Some(at(23, 8, 30)));
    assert_eq!(next_run(&daily, at(23, 8, 30)), Some(at(24, 8, 30)), "estritamente depois");
    let weekdays = Schedule { kind: ScheduleKind::Weekdays, ..weekly(&[]) };
    assert_eq!(next_run(&weekdays, at(25, 9, 0)), Some(at(28, 8, 30)), "pula o fim de semana");
    assert_eq!(next_run(&weekly(&[0]), at(23, 9, 0)), Some(at(27, 8, 30)));
    assert_eq!(describe_schedule(&weekly(&[1, 3, 5])), "Seg, qua e sex às 08:30");
    assert_eq!(describe_schedule(&daily), "Todo dia às 08:30");
}

#[test]
fn the_form_is_checked() {
    let mut a = agent();
    let mut input = AgentInput::from(&a);
    input.schedule = weekly(&[]);
    assert!(a.apply(input.clone(), 0).unwrap_err().to_string().contains("dia da semana"));
    input.schedule = weekly(&[3, 3, 9]);
    input.criteria = vec!["- abre\n2. salva".into(), "abre".into()];
    a.apply(input, at(23, 9, 0)).unwrap();
    assert_eq!(a.schedule.days, [3]);
    assert_eq!(a.criteria, ["abre", "salva"]);
    assert_eq!(a.next_run_at, Some(at(30, 8, 30)));
}

#[test]
fn a_reply_is_judged_by_its_tagged_lines() {
    let reply = "```\nVeredito: ok\n```\n**Resumo:** fiz _tudo_\n- **Veredito:** parcial\nLição: use o npm ci\nLição: …";
    assert_eq!(summary_of(reply), "fiz tudo");
    assert_eq!(outcome_of(reply).verdict, Some(Verdict::Partial));
    assert_eq!(outcome_of(reply).error, "Parcial: fiz tudo");
    assert_eq!(lessons_of(reply), ["use o npm ci"]);
    assert_eq!(outcome_of("pronto").status, RunStatus::Ok, "sem veredito, a resposta basta");
    assert_eq!(check_of("Conferência: falhou: não abre"), (CheckResult::Failed, "não abre".into()));
    assert_eq!(check_of("sem linha").0, CheckResult::Unsure);
}

#[test]
fn the_loop_retries_then_checks_then_gives_up() {
    assert!(matches!(after_reply("Veredito: falhou", 1, true), Step::Retry { .. }));
    assert!(matches!(after_reply("Veredito: falhou", MAX_ATTEMPTS, true), Step::Finish(_)));
    assert!(matches!(after_reply("Veredito: precisa de você", 1, true), Step::Finish(_)));
    assert_eq!(after_reply("Veredito: ok", 1, true), Step::Check);
    assert!(matches!(after_check(CheckResult::Failed, "x".into(), 1), Step::Retry { .. }));
    let Step::Finish(last) = after_check(CheckResult::Failed, "x".into(), MAX_ATTEMPTS) else { panic!() };
    assert_eq!((last.verdict, last.error.as_str()), (Some(Verdict::Partial), "Conferência: x"));
}

#[test]
fn lessons_wait_for_a_yes_unless_the_run_fixed_a_problem() {
    let mut a = agent();
    running(&mut a, "1", Trigger::Manual);
    a.finish("1", end("Lição: a porta é 5173\nPedido sugerido: Resuma a semana\nCritério sugerido: há um resumo\nVeredito: falhou"), at(23, 9, 5));
    assert_eq!(a.lessons[0].status, LessonStatus::Pending);
    assert_eq!(a.suggestion.as_ref().unwrap().text, "Resuma a semana");
    assert_eq!(a.criteria_suggestion.as_ref().unwrap().items, ["há um resumo"]);

    running(&mut a, "2", Trigger::Manual);
    a.finish("2", end("Lição: rode o seed antes\nVeredito: ok"), at(23, 10, 0));
    assert_eq!((a.lessons[0].status, a.lessons[0].from.as_str()), (LessonStatus::Kept, "fixed"));
    assert_eq!(a.unseen, 2);
    assert!(!a.learn("Lição: Rode o  SEED antes", None, "chat", 0), "a mesma lição não entra duas vezes");

    a.answer_suggestion(true, 0);
    a.answer_criteria(false, 0);
    assert_eq!((a.prompt.as_str(), a.criteria.len()), ("Resuma a semana", 0));
    let id = a.lessons[0].id.clone();
    a.edit_lesson(LessonAction::Drop(id), 0).unwrap();
    a.edit_lesson(LessonAction::Add("rode o seed antes".into()), 0).unwrap();
    assert!(a.edit_lesson(LessonAction::Add("rode o seed antes".into()), 0).is_err());
}

#[test]
fn a_problem_is_tried_again_after_one_hour_and_then_four() {
    let mut a = agent();
    a.schedule = weekly(&[0]);
    let hour = 3_600_000;
    for (id, trigger, delay) in
        [("1", Trigger::Schedule, Some(1)), ("2", Trigger::Retry, Some(4)), ("3", Trigger::Retry, None)]
    {
        running(&mut a, id, trigger);
        a.finish(id, end("Veredito: falhou"), at(23, 10, 0));
        assert_eq!(a.retry_at, delay.map(|h| at(23, 10, 0) + h * hour));
    }
    assert_eq!(a.next_run_at, Some(at(27, 8, 30)), "sem mais tentativas, vale a agenda");
}

#[test]
fn opening_the_app_closes_what_was_left_and_catches_up_once() {
    let mut a = agent();
    a.schedule = weekly(&[3]);
    a.next_run_at = Some(at(23, 8, 30));
    running(&mut a, "1", Trigger::Schedule);
    assert!(a.recover(at(23, 12, 0)));
    assert!(a.runs[0].error.contains("fechou"));
    a.catch_up = false;
    assert!(!a.recover(at(23, 12, 0)));
    assert_eq!(a.next_run_at, Some(at(23, 13, 0)), "a interrompida é tentada de novo");
    a.places.insert("pc".into(), serde_json::json!({}));
    assert_eq!(a.wake_at(), None, "instalado em outro lugar, o app não roda");
}

#[test]
fn data_from_the_old_app_keeps_every_field() {
    let old = serde_json::json!({
        "id": "a1", "name": "n", "prompt": "p", "provider": "codex", "model": "", "projectId": null, "mode": "read",
        "schedule": { "kind": "manual", "time": "08:30", "days": [], "hours": 4 }, "nextRunAt": null,
        "suggestion": null, "versions": [{ "n": 1 }], "proposal": null,
        "runs": [{ "id": "r", "at": 1, "endedAt": null, "trigger": "catch-up", "status": "ok", "chatId": null,
            "summary": "", "error": "", "usage": { "input": 2 } }],
    });
    let a: Agent = serde_json::from_value(old).unwrap();
    assert_eq!(a.runs[0].trigger, Trigger::CatchUp);
    let back = serde_json::to_value(&a).unwrap();
    assert_eq!(back["versions"][0]["n"], 1);
    assert_eq!(back["runs"][0]["usage"]["input"], 2);
}

#[test]
fn the_prompt_carries_what_the_agent_knows() {
    let mut a = agent();
    a.criteria = vec!["abre".into()];
    a.lessons = vec![
        Lesson { text: "mantida".into(), status: LessonStatus::Kept, ..Default::default() },
        Lesson { text: "por aprovar".into(), ..Default::default() },
    ];
    running(&mut a, "1", Trigger::Manual);
    a.finish("1", end("Resumo: quebrou\nVeredito: falhou"), at(23, 9, 30));
    let skills = [SkillText { name: "rev".into(), body: "corpo".into() }];
    let ctx = PromptContext { project_name: "Site", skills: &skills, standalone: false };
    let prompt = build_prompt(&a, at(23, 14, 30), &ctx);
    assert!(prompt.contains("quarta-feira, 23 de dezembro de 2026 às 14:30"));
    assert!(prompt.contains("- mantida") && !prompt.contains("por aprovar"));
    assert!(prompt.contains("Falhou: quebrou") && prompt.contains("<skill nome=\"rev\">"));
    assert!(prompt.ends_with("## Tarefa\nResuma o dia"));
    assert_eq!(check_model(&a), "claude-sonnet-5-5");
}
