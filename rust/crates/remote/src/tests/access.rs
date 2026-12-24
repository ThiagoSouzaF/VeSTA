//! As proteções: quem entra, por onde e até quando.

use std::time::Duration;

use serde_json::json;
use tokio::{io::AsyncReadExt, net::TcpStream};
use vesta_contract::{ai::Mode, remote::*};

use super::support::*;
use crate::Timings;

const DAY: i64 = 24 * 60 * 60 * 1000;

fn quick() -> Timings {
    Timings {
        header: Duration::from_millis(300),
        socket_auth: Duration::from_millis(300),
        approval: Duration::from_millis(400),
        heartbeat: Duration::from_millis(100),
        ..Timings::default()
    }
}

async fn refused(port: u16) -> bool {
    TcpStream::connect(("127.0.0.1", port)).await.is_err()
}

#[tokio::test]
async fn off_by_default_with_no_port_open_and_closed_again_when_turned_off() {
    let desk = Desk::off(Timings::default(), "{}", json!({}));
    let status = desk.hub.ask(GetRemoteStatus).await.unwrap();
    assert!(!status.enabled && !status.running && status.listening.is_empty());
    assert!(refused(desk.port).await);
    assert!(desk.hub.ask(CreatePairing).await.is_err());

    let on = desk.enable(true).await;
    assert_eq!(on.listening, [format!("http://127.0.0.1:{}", desk.port)]);
    assert_eq!(desk.request("GET", "/api/health").send().await.status, 200);
    desk.enable(false).await;
    assert!(refused(desk.port).await);
}

#[tokio::test]
async fn the_tailscale_mode_without_tailscale_does_not_fall_back_to_another_network() {
    let desk = Desk::off(Timings::default(), "{}", json!({ "bind": "tailscale" }));
    let change = ConfigureRemote { enabled: Some(true), ..Default::default() };
    let status = desk.hub.ask(change).await.unwrap();
    assert!(!status.running && status.error.contains("Tailscale"));
    assert!(refused(desk.port).await);
}

#[tokio::test]
async fn pairing_needs_the_code_and_a_yes_on_the_computer() {
    let desk = Desk::on().await;
    let pairing = desk.hub.ask(CreatePairing).await.unwrap();
    assert!(pairing.url.ends_with(&format!("/#pair={}", pairing.code)) && !pairing.secure);
    assert!(pairing.qr_png.starts_with(b"\x89PNG"));
    assert_eq!(desk.pair("codigo-inventado-123").send().await.status, 401);

    let waiting = tokio::spawn(desk.pair(&pairing.code).send());
    let asked = desk.approval().await;
    assert!(asked.message.contains("'Pixel' (127.0.0.1)") && asked.ok_label == "Autorizar");
    // Um segundo celular não gasta o código dele enquanto o primeiro espera.
    let second = desk.code().await;
    assert_eq!(desk.pair(&second).send().await.status, 429);
    desk.answer(true).await;
    let answer = waiting.await.unwrap();
    assert_eq!(answer.status, 200);
    let token = answer.json()["token"].as_str().unwrap().to_owned();
    assert_eq!(desk.call(&token, "usage", json!({})).send().await.status, 200);
    let saved: serde_json::Value = desk.store.record("remote").unwrap().unwrap();
    assert!(!saved.to_string().contains(&token), "só o hash é gravado");
    assert_eq!(desk.pair(&pairing.code).send().await.status, 401, "uso único");

    let waiting = tokio::spawn(desk.pair(&second).send());
    desk.answer(false).await;
    assert_eq!(waiting.await.unwrap().status, 403);
    assert_eq!(desk.hub.ask(GetRemoteStatus).await.unwrap().devices.len(), 1);
}

#[tokio::test]
async fn silence_on_the_computer_refuses() {
    let desk = Desk::on_with(quick()).await;
    let code = desk.code().await;
    assert_eq!(desk.pair(&code).send().await.status, 408);
    assert!(desk.hub.ask(RemoteApprovals).await.unwrap().is_empty());
    assert!(desk.hub.ask(GetRemoteStatus).await.unwrap().devices.is_empty());
}

#[tokio::test]
async fn guessing_is_slowed_down_but_never_locks_out_a_paired_device() {
    let (desk, token) = Desk::paired(Timings::default()).await;
    let mut last = 0;
    for _ in 0..7 {
        last = desk.pair("codigo-errado-000000").send().await.status;
    }
    assert_eq!(last, 429);
    let guess = "x".repeat(43);
    for _ in 0..11 {
        last = desk.call(&guess, "usage", json!({})).send().await.status;
    }
    assert_eq!(last, 429);
    assert_eq!(desk.call(&token, "usage", json!({})).send().await.status, 200);
    // Pelo proxy local, cada aparelho tem o seu limite.
    let other = desk.call(&guess, "usage", json!({})).header("X-Forwarded-For", "100.70.0.2");
    assert_eq!(other.send().await.status, 401);
}

#[tokio::test]
async fn foreign_hosts_and_origins_are_refused_and_every_answer_is_hardened() {
    let desk = Desk::on().await;
    let health = || desk.request("GET", "/api/health");
    assert_eq!(health().header("Host", "evil.example").send().await.status, 421);
    assert_eq!(health().header("Origin", "https://evil.example").send().await.status, 403);
    let page = desk.request("GET", "/").send().await;
    assert_eq!(page.status, 200);
    for header in [
        "content-security-policy: default-src 'self'",
        "frame-ancestors 'none'",
        "x-content-type-options: nosniff",
        "x-frame-options: deny",
        "referrer-policy: no-referrer",
        "cross-origin-resource-policy: same-origin",
    ] {
        assert!(page.head.contains(header), "{header}");
    }
    assert!(!page.head.contains("access-control-"), "sem CORS");

    let zipped = desk.request("GET", "/assets/a.js").header("Accept-Encoding", "gzip").send().await;
    assert!(zipped.head.contains("content-encoding: gzip") && zipped.head.contains("immutable"));
    for path in ["/../fora.json", "/%2e%2e/fora.json", "/..%2ffora.json", "/..%5cfora.json", "/a.exe"] {
        let answer = desk.request("GET", path).send().await;
        assert!(matches!(answer.status, 400 | 404), "{path}: {}", answer.status);
    }
    assert_eq!(desk.request("DELETE", "/index.html").send().await.status, 405);
}

#[tokio::test]
async fn only_authenticated_bounded_and_listed_requests_run() {
    let (desk, token) = Desk::paired(Timings::default()).await;
    assert_eq!(desk.post("/api/call", &json!({ "method": "usage" })).send().await.status, 401);
    let form = desk.call(&token, "usage", json!({})).header("Content-Type", "text/plain");
    assert_eq!(form.send().await.status, 415);
    // Recusado pelo tamanho declarado, antes de ler o corpo.
    let huge = desk.call(&token, "usage", json!({})).header("Content-Length", "307200");
    assert_eq!(huge.send().await.status, 413);
    for method in ["addProject", "openTerminal", "saveSettings", "deleteChat"] {
        assert_eq!(desk.call(&token, method, json!({})).send().await.status, 403, "{method}");
    }
    assert!(desk.calls().is_empty());

    let upload = || {
        desk.request("POST", "/api/upload")
            .header("Content-Type", "application/octet-stream")
            .header("X-Vesta-Name", "foto%201.png")
    };
    assert_eq!(upload().body(vec![1; 10]).send().await.status, 401);
    let too_big = upload().bearer(&token).header("Content-Length", "31457281").send().await;
    assert_eq!(too_big.status, 413);
    let sent = upload().bearer(&token).body(vec![1; 10]).send().await;
    assert_eq!(sent.status, 200);
    assert_eq!(sent.json()["result"]["name"], "foto 1.png");
    assert!(!String::from_utf8_lossy(&sent.body).contains("segredo"), "sem o caminho");
    assert_eq!(desk.calls(), ["stage foto 1.png 10"]);
}

#[tokio::test]
async fn full_access_from_the_phone_needs_a_yes_on_the_computer() {
    let (desk, token) = Desk::paired(Timings::default()).await;
    desk.world.lock().unwrap().chats = vec![head("c1", Mode::Ask), head("c2", Mode::Edit)];
    let create = |args| desk.call(&token, "createChat", args);
    assert_eq!(create(json!({ "provider": "claude" })).send().await.status, 200);
    assert_eq!(create(json!({ "provider": "drael", "mode": "ask" })).send().await.status, 200);
    assert_eq!(desk.calls(), ["create Ask", "create Read"]);

    let waiting = tokio::spawn(create(json!({ "provider": "claude", "mode": "edit" })).send());
    let asked = desk.answer(false).await;
    assert!(asked.message.contains("\"Pixel\"") && asked.message.contains("acesso completo"));
    assert_eq!(waiting.await.unwrap().status, 403);
    assert_eq!(desk.calls().len(), 2, "nada foi criado sem o sim");

    let edit = |id: &str| desk.call(&token, "updateChat", json!({ "id": id, "mode": "edit" }));
    let waiting = tokio::spawn(edit("c1").send());
    desk.answer(true).await;
    assert_eq!(waiting.await.unwrap().status, 200);
    // Quem já tinha acesso completo não pergunta de novo.
    assert_eq!(edit("c2").send().await.status, 200);
    assert_eq!(desk.calls()[2..], ["update c1 Some(Edit)", "update c2 Some(Edit)"]);
}

#[tokio::test]
async fn a_device_revoked_while_waiting_does_not_get_full_access() {
    let (desk, token) = Desk::paired(Timings::default()).await;
    let args = json!({ "provider": "claude", "mode": "edit" });
    let waiting = tokio::spawn(desk.call(&token, "createChat", args).send());
    let asked = desk.approval().await;
    desk.hub.ask(RevokeDevice("d1".into())).await.unwrap();
    desk.hub.ask(AnswerApproval { id: asked.id, allow: true }).await.unwrap();
    assert_eq!(waiting.await.unwrap().status, 401);
    assert!(desk.calls().is_empty());
}

#[tokio::test]
async fn an_expired_device_must_pair_again() {
    let (config, token) = Desk::saved_device(31 * DAY);
    let desk = Desk::off(Timings::default(), "{}", config);
    desk.enable(true).await;
    let answer = desk.call(&token, "usage", json!({})).send().await;
    assert_eq!((answer.status, answer.json()["code"].as_str()), (401, Some("expired")));
    let mut socket = desk.socket().await;
    socket.say(json!({ "t": "auth", "token": token })).await;
    assert_eq!(socket.next().await.unwrap()["code"], "expired");
    assert_eq!(socket.next().await, Err(4410));
}

#[tokio::test]
async fn the_socket_needs_a_token_in_time_and_revocation_cuts_it() {
    let (desk, token) = Desk::paired(quick()).await;
    assert_eq!(desk.socket().await.next().await, Err(4401), "sem autenticar a tempo");
    let mut wrong = desk.socket().await;
    wrong.say(json!({ "t": "auth", "token": "y".repeat(43) })).await;
    assert_eq!(wrong.next().await.unwrap()["ok"], false);
    assert_eq!(wrong.next().await, Err(4401));

    let mut socket = desk.live(&token).await;
    assert_eq!(socket.next().await.unwrap()["t"], "hb");
    assert_eq!(desk.hub.ask(GetRemoteStatus).await.unwrap().clients, 1);
    let status = desk.hub.ask(RevokeDevice("d1".into())).await.unwrap();
    assert!(status.devices.is_empty() && status.clients == 0);
    while let Ok(message) = socket.next().await {
        assert_eq!(message["t"], "hb");
    }
    assert_eq!(desk.call(&token, "usage", json!({})).send().await.status, 401);

    // Mensagem grande demais derruba a conexão.
    let mut big = desk.socket().await;
    big.say(json!({ "t": "auth", "token": "z".repeat(5000) })).await;
    assert!(big.next().await.is_err());
}

#[tokio::test]
async fn silent_connections_are_closed() {
    let desk = Desk::on_with(quick()).await;
    let mut stream = TcpStream::connect(("127.0.0.1", desk.port)).await.unwrap();
    let mut out = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut out));
    assert!(read.await.is_ok(), "a conexão parada continuou aberta");

    // Mesmo pingando cabeçalhos devagar, sem token a conexão tem prazo.
    let times = Timings { pre_auth: Duration::from_millis(300), ..Timings::default() };
    let desk = Desk::on_with(times).await;
    let mut stream = TcpStream::connect(("127.0.0.1", desk.port)).await.unwrap();
    let read = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut out));
    assert!(read.await.is_ok());
}

#[tokio::test]
async fn only_our_own_tailscale_publication_is_undone() {
    let ours = |port: u16| {
        format!(
            r#"{{"Web":{{"pc.t.ts.net:443":{{"Handlers":{{"/":{{"Proxy":"http://127.0.0.1:{port}"}}}}}}}}}}"#
        )
    };
    let off = "serve --https=443 off";
    let ran = |desk: &Desk| desk.tailscale.lock().unwrap().iter().any(|c| c == off);

    // Sem a marca de que foi o VeSTA, nada é desfeito nem ao desligar nem ao fechar.
    let desk = Desk::off(Timings::default(), &ours(5000), json!({ "port": 5000 }));
    desk.enable(false).await;
    desk.hub.stop().await;
    assert!(!ran(&desk));

    for close_app in [false, true] {
        let config = json!({ "port": 5000, "serveOwnedPort": 5000, "enabled": true });
        let desk = Desk::off(Timings::default(), &ours(5000), config);
        if close_app {
            desk.hub.stop().await;
        } else {
            desk.hub.ask(ConfigureRemote { enabled: Some(false), ..Default::default() }).await.unwrap();
        }
        assert!(ran(&desk));
        let saved: serde_json::Value = desk.store.record("remote").unwrap().unwrap();
        assert!(saved["serveOwnedPort"].is_null());
    }

    // A marca existe, mas a 443 agora serve outra coisa.
    let config = json!({ "port": 5000, "serveOwnedPort": 5000, "enabled": true });
    let desk = Desk::off(Timings::default(), &ours(3000), config);
    desk.hub.stop().await;
    assert!(!ran(&desk));
}
