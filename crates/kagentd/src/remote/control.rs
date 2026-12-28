//! The control connection (remote.md section 6.3), the daemon's side: a WebSocket the Gateway opens with its key. One at a time. While it
//! stands the Gateway knows the Paired devices; when it ends the Gateway lets nobody in.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use kagent_core::protocol::AgentEvent;
use kagent_core::remote::wire::{is_base64url, Hello, ToDaemon, ToGateway, FINGERPRINT, MOST, PING, SILENCE};
use kagent_core::remote::{one_line, Mode};
use serde_json::json;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{interval, timeout, Instant};

use super::Remote;

const LOST: &str = "the connection to the Gateway was lost";
pub(super) const CUT: &str = "the Gateway key or the remote-access settings changed";
const REPLACED: &str = "another Gateway took the connection";

/// The Gateway as the daemon knows it.
#[derive(Default)]
pub struct Control {
    live: Mutex<Option<Live>>,
    next: AtomicU64,
}

struct Live {
    id: u64,
    hello: Hello,
    since: DateTime<Utc>,
    out: mpsc::UnboundedSender<ToGateway>,
    /// Dropped when another connection takes this one's place: its loop ends.
    _stand: oneshot::Sender<()>,
}

/// One connection that stands: what goes out on it, and the word that another took its place.
struct Attached {
    id: u64,
    out: mpsc::UnboundedReceiver<ToGateway>,
    replaced: oneshot::Receiver<()>,
}

/// What the page shows of a Gateway that runs.
#[derive(Debug, Clone)]
pub struct Running {
    pub hello: Hello,
    pub since: DateTime<Utc>,
}

impl Remote {
    /// The Gateway that stands behind the control connection now.
    pub fn gateway(&self) -> Option<Running> {
        self.control.live.lock().unwrap().as_ref().map(|l| Running { hello: l.hello.clone(), since: l.since })
    }

    /// Say something to the Gateway: the id of its connection. `None`: there is none.
    pub fn tell_gateway(&self, message: ToGateway) -> Option<u64> {
        self.control.live.lock().unwrap().as_ref().filter(|l| l.out.send(message).is_ok()).map(|l| l.id)
    }

    /// The list changed: the Gateway lets in who is on it now.
    pub fn send_devices(&self) {
        // Read under the lock, as in `attach`: of two changes at once the later list is sent last.
        let live = self.control.live.lock().unwrap();
        if let Some(l) = live.as_ref() {
            // A connection that is ending needs no list.
            let _ = l.out.send(ToGateway::Devices(self.devices.for_the_gateway()));
        }
    }

    /// A Gateway that runs with other settings than those in force is not taken: after a change of the mode an old one must not go on.
    fn takes(&self, hello: &Hello) -> bool {
        let Ok(listen) = self.listens() else { return false };
        (hello.mode, hello.address.as_str(), hello.port, hello.advertise.as_str()) == (listen.mode, listen.address.to_string().as_str(), listen.port, listen.advertise.as_str())
            && is_base64url(&hello.fingerprint, FINGERPRINT)
            && (1..=64).contains(&hello.version.len())
            && one_line(&hello.version) == hello.version
    }

    fn attach(&self, hello: Hello) -> Attached {
        let (out_tx, out) = mpsc::unbounded_channel();
        let (stand, replaced) = oneshot::channel();
        let id = self.control.next.fetch_add(1, Ordering::Relaxed);
        self.detach(None, REPLACED);
        let started = json!({"event": "started", "mode": hello.mode, "address": hello.address, "port": hello.port, "fingerprint": hello.fingerprint, "public": hello.mode == Mode::Public});
        {
            // The list is read under the lock: a change that comes after it finds this connection and is sent too.
            let mut live = self.control.live.lock().unwrap();
            let _ = out_tx.send(ToGateway::Devices(self.devices.for_the_gateway()));
            *live = Some(Live { id, hello, since: Utc::now(), out: out_tx, _stand: stand });
        }
        self.note(started);
        let _ = self.events.send(AgentEvent::RemoteChanged);
        Attached { id, out, replaced }
    }

    /// The connection `id` ended (`None`: whichever stands). One that was replaced already is over.
    pub(super) fn detach(&self, id: Option<u64>, why: &str) {
        {
            let mut live = self.control.live.lock().unwrap();
            if live.as_ref().is_none_or(|l| id.is_some_and(|id| id != l.id)) {
                return;
            }
            *live = None;
        }
        self.gateway_is_gone();
        // systemd knows the status a moment later; `GET /api/remote` asks it.
        self.note(json!({"event": "stopped", "status": null, "sentence": why}));
        let _ = self.events.send(AgentEvent::RemoteChanged);
    }

    fn is_current(&self, id: u64) -> bool {
        self.control.live.lock().unwrap().as_ref().is_some_and(|l| l.id == id)
    }

    /// What the Gateway says after its hello.
    fn heard(&self, message: ToDaemon) {
        match message {
            ToDaemon::RefusedHandshakes { count, sources, since } => self.note(json!({"event": "refusedHandshakes", "count": count, "sources": sources, "since": since})),
            // A second hello changes nothing.
            ToDaemon::Hello(_) => {}
            ToDaemon::PairingState { open, error } => self.listener_is(open, error),
            ToDaemon::RemoteSession { device, id, state, requests, .. } => self.session(&device, &id, state, requests),
            ToDaemon::ApkDownload { device, id, version_code, bytes } => self.apk_download(&device, &id, version_code, bytes),
            // Its answer to a `drop`, which the end of a device sends (section 10).
            ToDaemon::Dropped { device, connections } => {
                tracing::info!("{connections} connections of {} were closed", one_line(&device));
                // Nobody may wait for it any more.
                let _ = self.dropped.send(device);
            }
        }
    }

    /// What ends with the Gateway.
    fn gateway_is_gone(&self) {
        self.pairing_lost();
        self.sessions_lost();
    }
}

/// `GET /api/gateway/control`, behind the Gateway's own door.
pub async fn connect(State(remote): State<Arc<Remote>>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
    // Subscribed before the key is read again: a key or a mode that ends in between still closes this socket.
    let cut = remote.cut();
    if let Err(refusal) = remote.authenticate_gateway(&headers) {
        return refusal.error().into_response();
    }
    ws.max_message_size(MOST).max_frame_size(MOST).on_upgrade(move |socket| talk(remote, socket, cut))
}

async fn talk(remote: Arc<Remote>, mut socket: WebSocket, mut cut: watch::Receiver<()>) {
    let hello = tokio::select! {
        _ = cut.changed() => None,
        first = timeout(SILENCE, hello(&mut socket)) => first.ok().flatten(),
    };
    if let Some(hello) = hello {
        if remote.takes(&hello) {
            let mut attached = remote.attach(hello);
            let id = attached.id;
            let why = tokio::select! {
                _ = cut.changed() => CUT,
                _ = &mut attached.replaced => REPLACED,
                _ = pump(&remote, id, &mut socket, &mut attached.out) => LOST,
            };
            remote.detach(Some(id), why);
        } else {
            tracing::warn!("a Gateway that runs with other settings than those in force was refused");
        }
    }
    // The other side may be gone: the connection ends either way.
    let _ = timeout(Duration::from_secs(1), socket.send(Message::Close(None))).await;
}

/// The first message, which must be the hello.
async fn hello(socket: &mut WebSocket) -> Option<Hello> {
    loop {
        match socket.recv().await?.ok()? {
            Message::Text(text) => match serde_json::from_str(&text) {
                Ok(ToDaemon::Hello(hello)) => return Some(hello),
                _ => return None,
            },
            Message::Ping(_) | Message::Pong(_) => {}
            Message::Binary(_) | Message::Close(_) => return None,
        }
    }
}

/// Carry messages both ways until the connection is lost: an error, a message that is none of the table, or silence.
async fn pump(remote: &Remote, id: u64, socket: &mut WebSocket, out: &mut mpsc::UnboundedReceiver<ToGateway>) {
    let mut ping = interval(PING);
    let mut heard = Instant::now();
    loop {
        let send = tokio::select! {
            message = out.recv() => {
                let Some(text) = message.and_then(|m| serde_json::to_string(&m).ok()) else { return };
                Message::Text(text.into())
            }
            _ = ping.tick() => Message::Ping(Default::default()),
            _ = tokio::time::sleep_until(heard + SILENCE) => return,
            frame = socket.recv() => {
                heard = Instant::now();
                match frame {
                    Some(Ok(Message::Text(text))) => match serde_json::from_str::<ToDaemon>(&text) {
                        Ok(message) if remote.is_current(id) => remote.heard(message),
                        _ => return,
                    },
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    _ => return,
                }
                continue;
            }
        };
        if !matches!(timeout(SILENCE, socket.send(send)).await, Ok(Ok(()))) {
            return;
        }
    }
}
