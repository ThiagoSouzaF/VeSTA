//! O WebSocket dos eventos. O token vem no primeiro recado, nunca na URL.

use std::{net::IpAddr, sync::atomic::Ordering, time::Duration};

use futures::{SinkExt, StreamExt};
use hyper::upgrade::Upgraded;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::time::{Instant, timeout};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        protocol::{CloseFrame, Role, WebSocketConfig},
    },
};
use vesta_contract::now;

use crate::{
    clients::Inbox,
    config::Device,
    http::EXPIRED,
    server::{Conn, Server},
};

/// O celular só manda o token e `ping`.
const MAX_MESSAGE: usize = 4096;
const SEND_LIMIT: Duration = Duration::from_secs(30);

type Socket = WebSocketStream<TokioIo<Upgraded>>;

pub async fn serve(server: &Server, conn: &Conn, ip: IpAddr, io: TokioIo<Upgraded>) {
    let config =
        WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE)).max_frame_size(Some(MAX_MESSAGE));
    let mut socket = WebSocketStream::from_raw_socket(io, Role::Server, Some(config)).await;
    let Some(device) = authenticate(server, ip, &mut socket).await else { return };
    conn.slot.authed();
    server.core.touch(&device.id, &ip.to_string());
    let inbox = server.clients.add(&device.id);
    let id = inbox.id;
    // Revogado entre a conferência e a entrada na lista.
    if server.core.device(&device.id).is_none() {
        server.clients.remove(id);
        return close(&mut socket, 4403, "revoked").await;
    }
    let ready = json!({ "t": "ready", "device": { "id": device.id, "name": device.name } });
    if send(&mut socket, ready.to_string()).await {
        live(server, &device.id, inbox, &mut socket).await;
    }
    server.clients.remove(id);
}

/// O primeiro recado: `{ t: "auth", token }`.
async fn authenticate(server: &Server, ip: IpAddr, socket: &mut Socket) -> Option<Device> {
    let first = match timeout(server.times.socket_auth, socket.next()).await {
        Ok(Some(Ok(Message::Text(text)))) => text,
        Ok(_) => return None,
        Err(_) => {
            close(socket, 4401, "auth timeout").await;
            return None;
        }
    };
    let Ok(message) = serde_json::from_str::<Value>(&first) else {
        close(socket, 4400, "bad message").await;
        return None;
    };
    let token = message["token"].as_str().filter(|_| message["t"] == "auth").unwrap_or_default();
    let device = server.core.owner_of(token);
    let expired = device.as_ref().is_some_and(|d| d.expired(now()));
    if let Some(device) = device.filter(|_| !expired) {
        return Some(device);
    }
    // Como no HTTP, só tokens desconhecidos ou expirados contam no limite.
    let key = ip.to_string();
    if server.limiters.auth.check(&key, now()).is_err() {
        close(socket, 4429, "rate limited").await;
        return None;
    }
    server.limiters.auth.hit(&key, now());
    let mut reply = json!({ "t": "auth", "ok": false });
    if expired {
        reply["code"] = "expired".into();
        reply["error"] = EXPIRED.into();
    }
    send(socket, reply.to_string()).await;
    let (code, reason) = if expired { (4410, "expired") } else { (4401, "unauthorized") };
    close(socket, code, reason).await;
    None
}

async fn live(server: &Server, device: &str, mut inbox: Inbox, socket: &mut Socket) {
    let mut beat = tokio::time::interval_at(Instant::now() + server.times.heartbeat, server.times.heartbeat);
    let mut alive = true;
    loop {
        tokio::select! {
            biased;
            _ = inbox.close.changed() => {
                let code = *inbox.close.borrow();
                return close(socket, code, "revoked").await;
            }
            _ = beat.tick() => {
                // Uma conexão aberta há meses ainda obedece à revogação e à validade.
                match server.core.device(device) {
                    None => return close(socket, 4403, "revoked").await,
                    Some(d) if d.expired(now()) => return close(socket, 4410, "expired").await,
                    Some(_) => {}
                }
                if !std::mem::take(&mut alive) {
                    return;
                }
                server.core.seen(device);
                if !matches!(timeout(SEND_LIMIT, socket.send(Message::Ping(Default::default()))).await, Ok(Ok(()))) {
                    return;
                }
                server.clients.send(inbox.id, &json!({ "t": "hb", "at": now() }).to_string());
            }
            Some(text) = inbox.messages.recv() => {
                let size = text.len();
                if !send(socket, text).await {
                    return;
                }
                inbox.queued.fetch_sub(size, Ordering::SeqCst);
            }
            incoming = socket.next() => match incoming {
                Some(Ok(Message::Text(text))) => {
                    alive = true;
                    let Ok(message) = serde_json::from_str::<Value>(&text) else {
                        return close(socket, 4400, "bad message").await;
                    };
                    if message["t"] == "ping" {
                        server.clients.send(inbox.id, &json!({ "t": "hb", "at": now() }).to_string());
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return,
                Some(Ok(_)) => alive = true,
            }
        }
    }
}

async fn send(socket: &mut Socket, text: String) -> bool {
    matches!(timeout(SEND_LIMIT, socket.send(Message::text(text))).await, Ok(Ok(())))
}

async fn close(socket: &mut Socket, code: u16, reason: &str) {
    let frame = CloseFrame { code: code.into(), reason: reason.to_owned().into() };
    // Se o outro lado já sumiu, a conexão é solta do mesmo jeito.
    let _ = timeout(Duration::from_secs(5), socket.close(Some(frame))).await;
}
