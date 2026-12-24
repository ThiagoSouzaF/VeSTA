//! Um membro numa VPS: o turno vai pelos pedidos dos lugares (de mentira aqui) e volta em linhas de ação.

use std::sync::atomic::{AtomicBool, Ordering};

use vesta_contract::places::*;

use super::*;

#[derive(Default)]
struct Vps {
    down: AtomicBool,
    started: Mutex<Vec<JobSpec>>,
    done: Mutex<Vec<Job>>,
}

fn serve_places(hub: &Hub, vps: &Arc<Vps>) {
    let v = vps.clone();
    hub.serve(move |_: PlaceBriefs| {
        let brief = PlaceBrief {
            id: "vps-1".into(),
            name: "Servidor".into(),
            online: !v.down.load(Ordering::SeqCst),
            runner_ready: true,
            ais: vec![Provider::Claude, Provider::Codex],
        };
        async { Ok(vec![brief]) }
    });
    let v = vps.clone();
    hub.serve(move |r: StartJob| {
        v.started.lock().unwrap().push(r.job);
        async { Ok(()) }
    });
    let v = vps.clone();
    hub.serve(move |_: PlaceJobs| {
        let done = v.done.lock().unwrap().clone();
        async { Ok(done) }
    });
    hub.serve(|_: ClearJob| async { Ok(()) });
}

#[tokio::test]
async fn a_member_on_a_server_waits_while_it_is_away_and_answers_with_action_lines() {
    let mut app = app();
    let vps = Arc::new(Vps::default());
    serve_places(&app.hub, &vps);
    let mut team_input = input();
    team_input.members[1].place = "vps-1".into();
    let id = app.create(team_input).await.id;
    vps.down.store(true, Ordering::SeqCst);
    app.hub.ask(StartTeam(id.clone())).await.unwrap();

    let lead = app.turn().await;
    app.task(&lead, "dev").await.unwrap();
    let held = |t: &Team| t.messages.iter().any(|m| m.extra.get("held") == Some(&json!(true)));
    app.until(held).await;
    assert!(vps.started.lock().unwrap().is_empty());

    vps.down.store(false, Ordering::SeqCst);
    lead.done("Distribuí.", 1);
    app.until(|t| t.member("dev").unwrap().busy).await;
    let team = app.team().await;
    assert!(!held(&team));
    let job = loop {
        if let Some(job) = vps.started.lock().unwrap().first().cloned() {
            break job;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    assert_eq!(job.folder, format!("{id}/dev"));
    assert!(job.prompt.contains("linhas de ação") && job.prompt.contains("O quadro agora:"));

    let text = "Fiz lá.\n`vesta_team_move {\"id\":\"T1\",\"coluna\":\"feito\"}`\n\
                - vesta_team_task {\"para\":\"dev\",\"titulo\":\"x\"}\nvesta_team_send {quebrado}";
    let result = JobResult {
        status: "ok".into(),
        text: text.into(),
        usage: Some(JobUsage { input: 7, cached: 0, output: 3 }),
        ..Default::default()
    };
    *vps.done.lock().unwrap() = vec![Job { id: job.id, state: JobState::Done, result: Some(result) }];
    // Qualquer mudança na equipe faz o revezamento ler a VPS sem esperar o próximo intervalo.
    app.hub.ask(PauseTeam(id)).await.unwrap();
    let team = app.until(|t| !t.member("dev").unwrap().busy).await;
    let dev = team.member("dev").unwrap();
    assert_eq!((team.tasks[0].column, dev.tokens, dev.last_line.as_str()), (Column::Done, 10, "Fiz lá."));
    let notes: Vec<&str> = team.messages.iter().map(|m| m.text.as_str()).collect();
    assert!(notes.iter().any(|n| n.contains("task recusado") && n.contains("Só o líder")), "{notes:?}");
    assert!(notes.iter().any(|n| n.contains("sem JSON válido")));
}
