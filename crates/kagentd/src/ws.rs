//! WebSocket `/ws?ticket=`: streams AgentEvents to UI clients. The ticket comes from `POST /api/socket-ticket` (token-guard.md section 4.2).

use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use futures::SinkExt;
use serde_json::json;

use crate::socket_ticket::{self, Gate, Purpose};
use crate::AppState;
use kagent_core::protocol::AgentEvent;

pub async fn ws_handler(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(params): Query<std::collections::HashMap<String, String>>,
    ws: WebSocketUpgrade,
) -> Response {
    // Before the credentials are read: a key that ends in between still closes this socket.
    let cut = st.remote.cut();
    let phone = match st.remote.authenticate_socket(&headers, "/ws") {
        Ok(phone) => phone,
        Err(refused) => return refused.into_response(),
    };
    let device = phone.as_ref().map(|p| p.device.as_str());
    let gate = socket_ticket::gate_for(&st.socket_tickets, &headers, &params, &Purpose::Events, device, crate::paths::port(), Instant::now());
    if let Some(refused) = socket_ticket::refusal(&gate) {
        return refused;
    }
    if gate == Gate::OldPage {
        return socket_ticket::tell_old_page(ws, serde_json::to_value(kagent_core::protocol::AgentEvent::notice("error", socket_ticket::OLD_PAGE)).unwrap_or_default());
    }
    let paired = phone.is_some();
    let out = phone.map(|p| st.remote.clone().until_out(p.device, cut));
    ws.on_upgrade(move |socket| client_loop(st, socket, out, paired))
}

/// The close code of a socket whose Paired device may not be here any more (remote.md section 10.1).
const REVOKED_CLOSE: u16 = 4003;

/// The close frame of such a socket.
pub fn revoked() -> Message {
    Message::Close(Some(CloseFrame { code: REVOKED_CLOSE, reason: "revoked".into() }))
}

/// Ends when the device of a remote socket may not be here any more; never for a socket of the machine itself.
pub async fn cut_off(out: Option<impl Future<Output = ()>>) {
    match out {
        Some(out) => out.await,
        None => std::future::pending().await,
    }
}

async fn client_loop(st: Arc<AppState>, mut socket: WebSocket, out: Option<impl Future<Output = ()>>, paired: bool) {
    // Around the whole loop: a phone that reads nothing (a send that waits) is cut off too.
    tokio::select! {
        _ = stream_events(&st, &mut socket, paired) => return,
        _ = cut_off(out) => {}
    }
    let _ = tokio::time::timeout(Duration::from_secs(1), socket.send(revoked())).await;
}

/// An event as a socket gets it; `paired`: the socket of a paired device (security-checks.md section 4).
fn event_text(mut ev: AgentEvent, paired: bool) -> serde_json::Result<String> {
    if let (true, AgentEvent::SettingsChanged { settings }) = (paired, &mut ev) {
        crate::seccheck::settings::for_phone(settings);
    }
    serde_json::to_string(&ev)
}

async fn stream_events(st: &AppState, socket: &mut WebSocket, paired: bool) {
    // Hello: version + current pending approvals so a reconnecting UI catches up.
    let hello = json!({
        "type": "hello",
        "version": st.version,
        "pendingApprovals": st.agent.broker().pending(),
    });
    if socket.send(Message::Text(hello.to_string().into())).await.is_err() {
        return;
    }

    let mut rx = st.events.subscribe();
    // What of the owner's files cannot be read, for every page that connects: nobody was there when the daemon read them (notices.md
    // section 9).
    for problem in st.problems() {
        let Ok(text) = serde_json::to_string(&problem.event()) else { continue };
        if socket.send(Message::Text(text.into())).await.is_err() {
            return;
        }
    }
    let mut last_seen = Instant::now();
    let mut ping_interval = tokio::time::interval(Duration::from_secs(20));
    ping_interval.tick().await; // first tick fires immediately; skip it
    loop {
        tokio::select! {
            ev = rx.recv() => match ev {
                Ok(ev) => {
                    let Ok(text) = event_text(ev, paired) else { continue };
                    if socket.send(Message::Text(text.into())).await.is_err() {
                        return;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                    let notice = json!({"type": "notice", "level": "warn", "text": format!("{n} events dropped, reload the session")});
                    if socket.send(Message::Text(notice.to_string().into())).await.is_err() {
                        return;
                    }
                }
                Err(_) => return, // broadcast closed: daemon is shutting down
            },
            _ = ping_interval.tick() => {
                if last_seen.elapsed() > Duration::from_secs(60) {
                    let _ = socket.close().await;
                    return;
                }
                if socket.send(Message::Ping(vec![].into())).await.is_err() {
                    return;
                }
            }
            frame = socket.recv() => match frame {
                Some(Ok(Message::Pong(_))) | Some(Ok(Message::Ping(_))) => last_seen = Instant::now(),
                Some(Ok(Message::Close(_))) | None => return,
                Some(Ok(_)) => {} // clients only listen
                Some(Err(_)) => return,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phones_socket_gets_the_switch_of_the_security_checks_only() {
        let ev = || AgentEvent::SettingsChanged { settings: serde_json::json!({"seccheck": {"enabled": true, "cloudReports": true, "targets": [{"value": "example.org"}]}}) };
        let phone = event_text(ev(), true).unwrap();
        assert!(!phone.contains("example.org") && !phone.contains("cloudReports") && phone.contains("enabled"), "{phone}");
        assert!(event_text(ev(), false).unwrap().contains("example.org"));
    }
}
