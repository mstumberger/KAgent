//! One-time tickets that open the two WebSockets (token-guard.md section 4.2): the long-lived API token is in no address. The page
//! asks `POST /api/socket-ticket {socket, session?}` with the bearer header and opens `/ws?ticket=` or `/live?ticket=&session=`. A
//! ticket is good for 30 seconds and one use, bound to its socket (and a voice ticket to its session), kept in memory only and never
//! written to a log line. Both sockets also check the `Origin`: a browser sends no preflight for a WebSocket.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::server::{bad_request, token_eq, ApiResult};

/// How long a ticket is good for.
pub const TTL: Duration = Duration::from_secs(30);
/// Tickets kept at a time: one more drops the oldest.
pub const MAX: usize = 32;
/// What a page that still opens a socket with the token in its address is told before the socket closes.
pub const OLD_PAGE: &str = "This page is older than KAgent and connects the old way. Reload it (Ctrl+R) to connect again.";
/// The close code of that socket.
pub const OLD_PAGE_CLOSE: u16 = 4001;

/// What a ticket opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Purpose {
    /// `/ws`, the window's events.
    Events,
    /// `/live`, voice: the session it is for, `None` for a new voice session.
    Live(Option<String>),
}

/// The tickets that are still good.
#[derive(Default)]
pub struct SocketTickets {
    open: Mutex<VecDeque<(String, Purpose, Instant)>>,
}

impl SocketTickets {
    /// A new ticket for `purpose`: 64 hex characters from the system's randomness.
    pub fn issue(&self, purpose: Purpose, now: Instant) -> String {
        let value = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        let mut open = self.open.lock().unwrap();
        open.retain(|(_, _, until)| now < *until);
        while open.len() >= MAX {
            open.pop_front();
        }
        open.push_back((value.clone(), purpose, now + TTL));
        value
    }

    /// True once for a ticket made by `issue` for this `purpose` while it is good. A ticket that matches is used up whatever it
    /// was made for (shown on the other socket or with another session, it is refused and gone); a used, old, unknown or malformed
    /// value is false and uses up nothing else.
    pub fn redeem(&self, presented: &str, purpose: &Purpose, now: Instant) -> bool {
        let mut open = self.open.lock().unwrap();
        open.retain(|(_, _, until)| now < *until);
        if presented.len() != 64 || !presented.bytes().all(|b| b.is_ascii_hexdigit()) {
            return false;
        }
        let mut found = None;
        for (i, (v, _, _)) in open.iter().enumerate() {
            if token_eq(presented, v) {
                found = Some(i);
            }
        }
        match found.and_then(|i| open.remove(i)) {
            Some((_, made_for, _)) => made_for == *purpose,
            None => false,
        }
    }

    /// How many tickets are still good (tests).
    #[cfg(test)]
    pub fn len(&self, now: Instant) -> usize {
        self.open.lock().unwrap().iter().filter(|(_, _, until)| now < *until).count()
    }
}

/// Whether a socket may be opened from this `Origin`: none (a program) or the daemon's own page.
pub fn origin_allowed(origin: Option<&str>, port: u16) -> bool {
    origin.is_none_or(|o| o == format!("http://127.0.0.1:{port}") || o == format!("http://localhost:{port}"))
}

/// What the gate decided for an upgrade.
#[derive(Debug, PartialEq, Eq)]
pub enum Gate {
    /// The ticket was good: open the socket.
    Open,
    /// An old page sent the token in the address: open only to say "reload", then close.
    OldPage,
    /// 403: another origin.
    Forbidden,
    /// 401: no ticket, or a ticket that is not good for this.
    Refused,
}

/// The check of both sockets: the `Origin` first (a foreign page uses no ticket up), then the ticket. The token of an old page is not
/// compared: it gives no answer about the token.
pub fn gate(tickets: &SocketTickets, headers: &HeaderMap, query: &HashMap<String, String>, purpose: &Purpose, port: u16, now: Instant) -> Gate {
    let origin = headers.get(axum::http::header::ORIGIN).map(|v| v.to_str().unwrap_or("?"));
    if !origin_allowed(origin, port) {
        tracing::warn!("socket refused: another origin");
        return Gate::Forbidden;
    }
    match query.get("ticket") {
        Some(t) if tickets.redeem(t, purpose, now) => Gate::Open,
        Some(_) => {
            tracing::info!("socket refused: the ticket is used, expired, unknown or for something else");
            Gate::Refused
        }
        None if query.contains_key("token") => {
            tracing::info!("a socket came with the token in its address (an old page): told to reload");
            Gate::OldPage
        }
        None => Gate::Refused,
    }
}

/// The answer of a gate that does not open the socket; `None` for `Open` and `OldPage`.
pub fn refusal(g: &Gate) -> Option<Response> {
    let (status, code, message) = match g {
        Gate::Forbidden => (StatusCode::FORBIDDEN, "forbidden", "a socket of KAgent opens from KAgent's own page only"),
        Gate::Refused => (StatusCode::UNAUTHORIZED, "unauthorized", "a socket opens with a ticket of POST /api/socket-ticket"),
        _ => return None,
    };
    Some((status, Json(json!({"error": {"code": code, "message": message}}))).into_response())
}

/// The socket of an old page: one message that says why, then the close.
pub fn tell_old_page(ws: WebSocketUpgrade, message: Value) -> Response {
    ws.on_upgrade(move |mut socket: WebSocket| async move {
        let _ = socket.send(Message::Text(message.to_string().into())).await;
        let _ = socket.send(Message::Close(Some(CloseFrame { code: OLD_PAGE_CLOSE, reason: "reload the page".into() }))).await;
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Ask {
    socket: String,
    #[serde(default)]
    session: Option<String>,
}

/// `POST /api/socket-ticket {socket: "events"|"live", session?}` (bearer, like every `/api` route) -> `{ticket, expiresInSecs}`.
pub async fn issue_route(State(st): State<Arc<crate::AppState>>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    Ok(Json(issue_for(&st.socket_tickets, body, Instant::now())?))
}

/// The body of the route, checked, and the ticket.
pub fn issue_for(tickets: &SocketTickets, body: Value, now: Instant) -> ApiResult<Value> {
    let ask: Ask = serde_json::from_value(body).map_err(|e| bad_request(format!("a socket ticket is {{socket: \"events\"|\"live\", session?}}: {e}")))?;
    let session = ask.session.filter(|s| !s.is_empty());
    let purpose = match (ask.socket.as_str(), session) {
        ("events", None) => Purpose::Events,
        ("events", Some(_)) => return Err(bad_request("the events socket has no session")),
        ("live", s) => Purpose::Live(s),
        _ => return Err(bad_request("socket is \"events\" or \"live\"")),
    };
    Ok(json!({"ticket": tickets.issue(purpose, now), "expiresInSecs": TTL.as_secs()}))
}

#[cfg(test)]
#[path = "socket_ticket_tests.rs"]
mod tests;
