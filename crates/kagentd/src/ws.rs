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
use tokio::sync::broadcast;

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
    let events = st.events.clone();
    open(ws, &events, move || first_frames(&st, paired), out, paired)
}

/// The answer that opens the socket. Subscribed before it is given: what happens once the client has it, or while the first frames are
/// made, is waiting in `events` and is heard.
fn open(
    ws: WebSocketUpgrade,
    events: &broadcast::Sender<AgentEvent>,
    first: impl FnOnce() -> Vec<String> + Send + 'static,
    out: Option<impl Future<Output = ()> + Send + 'static>,
    paired: bool,
) -> Response {
    let events = events.subscribe();
    ws.on_upgrade(move |socket| client_loop(socket, events, first, out, paired))
}

/// What a client gets before the events: version and the approvals that are pending, so a page that connects again catches up; then what of
/// the owner's files cannot be read, because nobody was there when the daemon read them (notices.md section 9).
fn first_frames(st: &AppState, paired: bool) -> Vec<String> {
    let hello = json!({
        "type": "hello",
        "version": st.version,
        "pendingApprovals": st.agent.broker().pending(),
        "pendingSecretRequests": secret_cards(st.secret_requests.pending(), paired),
    });
    let problems = st.problems();
    std::iter::once(hello.to_string()).chain(problems.iter().filter_map(|p| serde_json::to_string(&p.event()).ok())).collect()
}

/// The secret cards that wait, for a window that connects while one does (secret-request.md section 4): none for a paired phone, which
/// never gets such a card.
fn secret_cards(waiting: Vec<serde_json::Value>, paired: bool) -> Vec<serde_json::Value> {
    if paired { Vec::new() } else { waiting }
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

async fn client_loop(mut socket: WebSocket, events: broadcast::Receiver<AgentEvent>, first: impl FnOnce() -> Vec<String>, out: Option<impl Future<Output = ()>>, paired: bool) {
    // Around the whole loop: a phone that reads nothing (a send that waits) is cut off too.
    tokio::select! {
        _ = stream_events(&mut socket, events, first, paired) => return,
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

async fn stream_events(socket: &mut WebSocket, mut events: broadcast::Receiver<AgentEvent>, first: impl FnOnce() -> Vec<String>, paired: bool) {
    for text in first() {
        if socket.send(Message::Text(text.into())).await.is_err() {
            return;
        }
    }
    let mut last_seen = Instant::now();
    let mut ping_interval = tokio::time::interval(Duration::from_secs(20));
    ping_interval.tick().await; // first tick fires immediately; skip it
    loop {
        tokio::select! {
            ev = events.recv() => match ev {
                Ok(ev) => {
                    // A card for a secret is the window's alone (secret-request.md section 4).
                    if paired && matches!(ev, AgentEvent::SecretRequest { .. }) {
                        continue;
                    }
                    let Ok(text) = event_text(ev, paired) else { continue };
                    if socket.send(Message::Text(text.into())).await.is_err() {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(n)) => {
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
    use futures::StreamExt;

    use super::*;

    #[test]
    fn a_phones_socket_is_told_of_no_waiting_secret_card() {
        let waiting = || vec![serde_json::json!({"sessionId": "s1", "id": "c1", "name": "shop-api", "reason": "x", "replace": false})];
        assert_eq!(secret_cards(waiting(), false), waiting());
        assert!(secret_cards(waiting(), true).is_empty());
    }

    #[test]
    fn a_phones_socket_gets_the_switch_of_the_security_checks_only() {
        let ev = || AgentEvent::SettingsChanged { settings: serde_json::json!({"seccheck": {"enabled": true, "cloudReports": true, "targets": [{"value": "example.org"}]}}) };
        let phone = event_text(ev(), true).unwrap();
        assert!(!phone.contains("example.org") && !phone.contains("cloudReports") && phone.contains("enabled"), "{phone}");
        assert!(event_text(ev(), false).unwrap().contains("example.org"));
    }

    /// api.md section 4: the events come at the two moments that are easy to miss, before the client has the answer that opens its socket
    /// and while its first frames are made.
    #[tokio::test]
    async fn a_socket_hears_what_happens_from_the_answer_that_opens_it() {
        let (events, _) = broadcast::channel(8);
        let handler = move |ws: WebSocketUpgrade| {
            let events = events.clone();
            async move {
                let meanwhile = events.clone();
                let first = move || {
                    let _ = meanwhile.send(AgentEvent::notice("info", "while the first frames are made"));
                    vec!["hello".to_string()]
                };
                let answer = open(ws, &events, first, None::<std::future::Ready<()>>, false);
                let _ = events.send(AgentEvent::RemoteChanged);
                answer
            }
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/ws", listener.local_addr().unwrap());
        let app = axum::Router::new().route("/ws", axum::routing::any(handler));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let (mut socket, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        for wanted in ["hello", "remoteChanged", "while the first frames are made"] {
            let frame = tokio::time::timeout(Duration::from_secs(10), socket.next()).await.unwrap_or_else(|_| panic!("never came: {wanted}"));
            let text = frame.unwrap().unwrap().into_text().unwrap();
            assert!(text.contains(wanted), "{wanted}: {text}");
        }
    }
}
