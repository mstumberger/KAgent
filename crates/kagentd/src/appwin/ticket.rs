//! One-time tickets that open a window (shell.md section 10.4): the long-lived API token is never on a
//! command line. The daemon (or a launcher, over `POST /api/ui/ticket`) makes a ticket and opens the window
//! with `#ticket=<id>`; the page exchanges it once for the token (`POST /api/ticket/redeem`). A ticket is
//! good for 30 seconds and one use, kept in memory only, and never written to a log line.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

/// How long a ticket is good for.
pub const TTL: Duration = Duration::from_secs(30);
/// Tickets kept at a time: a ninth drops the oldest.
pub const MAX: usize = 8;
/// What the page shows for a refused ticket.
pub const REFUSED: &str = "This window's ticket is used or expired. Open KAgent again from the tray.";

/// The tickets that are still good.
#[derive(Default)]
pub struct Tickets {
    open: Mutex<Vec<(String, Instant)>>,
}

impl Tickets {
    /// A new ticket: 64 hex characters from the system's randomness.
    pub fn issue(&self, now: Instant) -> String {
        let value = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        let mut open = self.open.lock().unwrap();
        open.retain(|(_, until)| now < *until);
        if open.len() >= MAX {
            open.remove(0);
        }
        open.push((value.clone(), now + TTL));
        value
    }

    /// True once for a ticket made by `issue` while it is good; a used, old, unknown or malformed one is
    /// false and uses up nothing else.
    pub fn redeem(&self, presented: &str, now: Instant) -> bool {
        let mut open = self.open.lock().unwrap();
        open.retain(|(_, until)| now < *until);
        if presented.len() != 64 || !presented.bytes().all(|b| b.is_ascii_hexdigit()) {
            return false;
        }
        match open.iter().position(|(v, _)| crate::server::token_eq(presented, v)) {
            Some(i) => {
                open.remove(i);
                true
            }
            None => false,
        }
    }

    /// How many tickets are still good (tests).
    #[cfg(test)]
    pub fn len(&self, now: Instant) -> usize {
        self.open.lock().unwrap().iter().filter(|(_, until)| now < *until).count()
    }
}

/// What the exchange needs: the tickets, the token it hands out, the daemon's port (its own origin).
#[derive(Clone)]
pub struct Door {
    pub tickets: Arc<Tickets>,
    pub token: Arc<String>,
    pub port: u16,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Body {
    ticket: String,
}

fn refusal(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({"error": {"code": code, "message": message}}))).into_response()
}

/// Whether a request may exchange a ticket at all: a loopback peer, and no `Origin` or the daemon's own.
pub fn allowed(peer: &SocketAddr, origin: Option<&str>, port: u16) -> bool {
    peer.ip().is_loopback() && origin.is_none_or(|o| o == format!("http://127.0.0.1:{port}") || o == format!("http://localhost:{port}"))
}

/// `POST /api/ticket/redeem {ticket}`: `{token}` once (no bearer: the ticket is the credential).
async fn redeem(State(door): State<Door>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, Json(body): Json<Body>) -> Response {
    let origin = headers.get(axum::http::header::ORIGIN).and_then(|v| v.to_str().ok());
    if !allowed(&peer, origin, door.port) {
        tracing::warn!("window ticket: refused a request from another peer or origin");
        return refusal(StatusCode::FORBIDDEN, "forbidden", "a ticket is taken from KAgent's own window on this machine only");
    }
    if door.tickets.redeem(&body.ticket, Instant::now()) {
        tracing::info!("window ticket accepted");
        return Json(json!({"token": door.token.as_str()})).into_response();
    }
    tracing::info!("window ticket refused (used, expired or unknown)");
    refusal(StatusCode::UNAUTHORIZED, "ticket_refused", REFUSED)
}

/// The exchange route, mounted beside the nested API (it takes no bearer token).
pub fn routes<S: Clone + Send + Sync + 'static>(door: Door) -> Router<S> {
    Router::new().route("/api/ticket/redeem", post(redeem)).with_state(door)
}

/// `POST /api/ui/ticket` (bearer, like every `/api` route): a ticket for a launcher outside the daemon.
pub async fn issue_route(State(st): State<Arc<crate::AppState>>) -> Json<serde_json::Value> {
    Json(json!({"ticket": st.windows.tickets().issue(Instant::now()), "expiresInSecs": TTL.as_secs()}))
}

#[cfg(test)]
#[path = "ticket_tests.rs"]
mod tests;
