//! Who is connected now (remote.md sections 8.1 and 10.1): all connections of a Paired device share one Remote session, which ends 60 s after
//! the last of them. The daemon hears when one opens and closes, and can have every connection of a device closed at once.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Utc;
use kagent_core::remote::wire::{SessionState, ToDaemon};
use rand::RngCore;
use tokio::sync::{mpsc, oneshot, Notify};
use tokio::time::{sleep_until, Instant};

use crate::quota::Quota;

/// The open connections of one device. One more takes the place of the one that rests longest.
pub const CONNECTIONS: usize = 16;

/// A Remote session outlives its last connection by this.
pub const LINGER: Duration = Duration::from_secs(60);

pub struct Sessions {
    linger: Duration,
    say: mpsc::UnboundedSender<ToDaemon>,
    open: Mutex<Open>,
    changed: Notify,
}

#[derive(Default)]
struct Open {
    /// By device id.
    sessions: HashMap<String, Session>,
    next: u64,
}

struct Session {
    id: String,
    requests: u64,
    connections: HashMap<u64, Connection>,
    quota: Arc<Quota>,
    /// When it ends, while no connection is open.
    ends: Option<Instant>,
}

struct Connection {
    /// Dropped: the connection closes.
    _close: oneshot::Sender<()>,
    /// Since when it carries no request; `None` while it does.
    rests: Option<Instant>,
}

/// One connection of a device, for as long as this is held.
pub struct Seat {
    sessions: Arc<Sessions>,
    device: String,
    session: String,
    quota: Arc<Quota>,
    number: u64,
    /// Ends when the daemon wants the device out.
    pub gone: oneshot::Receiver<()>,
}

/// The device behind a connection, and what the connection does now.
pub struct Presence {
    sessions: Arc<Sessions>,
    device: String,
    session: String,
    quota: Arc<Quota>,
    number: u64,
}

impl Presence {
    pub fn device(&self) -> &str {
        &self.device
    }

    /// The id of its Remote session.
    pub fn session(&self) -> &str {
        &self.session
    }

    /// What the device may use, all its connections together.
    pub fn quota(&self) -> &Quota {
        &self.quota
    }

    /// It begins to download this much of the app.
    pub fn downloads(&self, version_code: u32, bytes: u64) {
        // A daemon that is gone hears nothing: this connection ends with it.
        let _ = self.sessions.say.send(ToDaemon::ApkDownload { device: self.device.clone(), id: self.session.clone(), version_code, bytes });
    }

    /// A request begins.
    pub fn asks(&self) {
        self.is(None, 1);
    }

    /// Its answer is over.
    pub fn rests(&self) {
        self.is(Some(Instant::now()), 0);
    }

    fn is(&self, rests: Option<Instant>, requests: u64) {
        let mut open = self.sessions.open.lock().unwrap();
        let Some(s) = open.sessions.get_mut(&self.device) else { return };
        // The number is given once: a session that came after a drop does not have it.
        if let Some(c) = s.connections.get_mut(&self.number) {
            c.rests = rests;
            s.requests += requests;
        }
    }
}

impl Seat {
    pub fn presence(&self) -> Presence {
        Presence { sessions: self.sessions.clone(), device: self.device.clone(), session: self.session.clone(), quota: self.quota.clone(), number: self.number }
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut open = self.sessions.open.lock().unwrap();
        let Some(s) = open.sessions.get_mut(&self.device) else { return };
        // A number is given once: after a drop, a new session of the device does not lose a connection of its own here.
        if s.connections.remove(&self.number).is_some() && s.connections.is_empty() {
            s.ends = Some(Instant::now() + self.sessions.linger);
            self.sessions.changed.notify_one();
        }
    }
}

fn new_id() -> String {
    let mut b = [0u8; 4];
    rand::rng().fill_bytes(&mut b);
    format!("rs_{:08x}", u32::from_be_bytes(b))
}

impl Sessions {
    pub fn new(say: mpsc::UnboundedSender<ToDaemon>, linger: Duration) -> Arc<Self> {
        Arc::new(Self { linger, say, open: Default::default(), changed: Notify::new() })
    }

    fn tell(&self, device: &str, s: &Session, state: SessionState) {
        if state == SessionState::Closed {
            // The one line of a Remote session (section 8.2): no request is ever written.
            tracing::info!("Remote session {} of {device} is over: {} requests", s.id, s.requests);
        }
        // A daemon that is gone hears nothing: every connection ends with it.
        let _ = self.say.send(ToDaemon::RemoteSession { device: device.into(), id: s.id.clone(), state, requests: s.requests, at: Utc::now() });
    }

    /// A connection of `device` was let in. `None`: it has as many as it may, and none of them rests.
    pub fn enter(self: &Arc<Self>, device: &str) -> Option<Seat> {
        let (_close, gone) = oneshot::channel();
        let mut open = self.open.lock().unwrap();
        open.next += 1;
        let number = open.next;
        let s = open.sessions.entry(device.to_string()).or_insert_with(|| {
            let s = Session { id: new_id(), requests: 0, connections: HashMap::new(), quota: Quota::new(), ends: None };
            self.tell(device, &s, SessionState::Opened);
            s
        });
        if s.connections.len() >= CONNECTIONS {
            let oldest = s.connections.iter().filter_map(|(n, c)| c.rests.map(|at| (at, *n))).min()?.1;
            s.connections.remove(&oldest);
        }
        s.connections.insert(number, Connection { _close, rests: Some(Instant::now()) });
        s.ends = None;
        Some(Seat { sessions: self.clone(), device: device.into(), session: s.id.clone(), quota: s.quota.clone(), number, gone })
    }

    /// Close every connection of `device` and its session now; how many connections there were.
    pub fn drop_device(&self, device: &str) -> u32 {
        let Some(s) = self.open.lock().unwrap().sessions.remove(device) else { return 0 };
        self.tell(device, &s, SessionState::Closed);
        s.connections.len() as u32
    }

    /// End the sessions whose time is over. Never returns.
    pub async fn tend(&self) {
        loop {
            let next = self.open.lock().unwrap().sessions.values().filter_map(|s| s.ends).min();
            match next {
                Some(at) => tokio::select! {
                    _ = sleep_until(at) => {}
                    _ = self.changed.notified() => continue,
                },
                None => {
                    self.changed.notified().await;
                    continue;
                }
            }
            let now = Instant::now();
            self.open.lock().unwrap().sessions.retain(|device, s| {
                let over = s.ends.is_some_and(|at| at <= now);
                if over {
                    self.tell(device, s, SessionState::Closed);
                }
                !over
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: &str = "d_00000001";

    fn next(rx: &mut mpsc::UnboundedReceiver<ToDaemon>) -> Option<(String, String, SessionState, u64)> {
        match rx.try_recv().ok()? {
            ToDaemon::RemoteSession { device, id, state, requests, .. } => Some((device, id, state, requests)),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_connections_of_a_device_share_a_session_that_ends_a_minute_after_the_last() {
        let (say, mut said) = mpsc::unbounded_channel();
        let sessions = Sessions::new(say, LINGER);
        let tending = tokio::spawn({
            let s = sessions.clone();
            async move { s.tend().await }
        });
        let first = sessions.enter(PHONE).unwrap();
        let (_, id, state, _) = next(&mut said).unwrap();
        assert!(state == SessionState::Opened && kagent_core::remote::wire::is_short_id(&id, "rs_"));
        let second = sessions.enter(PHONE).unwrap();
        first.presence().asks();
        second.presence().asks();
        drop((first, second));
        tokio::time::sleep(LINGER - Duration::from_secs(1)).await;
        let third = sessions.enter(PHONE).unwrap();
        tokio::time::sleep(LINGER * 2).await;
        assert_eq!(next(&mut said), None, "a connection within the minute keeps it");
        drop(third);
        tokio::time::sleep(LINGER + Duration::from_secs(1)).await;
        assert_eq!(next(&mut said), Some((PHONE.into(), id.clone(), SessionState::Closed, 2)));
        let _again = sessions.enter(PHONE).unwrap();
        assert_ne!(next(&mut said).unwrap().1, id);
        tending.abort();
    }

    #[tokio::test]
    async fn a_dropped_device_loses_every_connection_and_nobody_else_does() {
        let (say, mut said) = mpsc::unbounded_channel();
        let sessions = Sessions::new(say, LINGER);
        let (mut a, mut b, mut other) = (sessions.enter(PHONE).unwrap(), sessions.enter(PHONE).unwrap(), sessions.enter("d_00000002").unwrap());
        assert_eq!((sessions.drop_device(PHONE), sessions.drop_device(PHONE)), (2, 0));
        assert!((&mut a.gone).await.is_err() && (&mut b.gone).await.is_err());
        assert!(other.gone.try_recv().is_err_and(|e| e == oneshot::error::TryRecvError::Empty));
        let states: Vec<_> = std::iter::from_fn(|| next(&mut said)).map(|(d, _, s, _)| (d, s)).collect();
        assert_eq!(states.last().unwrap(), &(PHONE.to_string(), SessionState::Closed));
        // The old connections end after the device is in again: the new session keeps its own.
        let mut new = sessions.enter(PHONE).unwrap();
        drop((a, b));
        assert!(new.gone.try_recv().is_err_and(|e| e == oneshot::error::TryRecvError::Empty));
        assert!(sessions.open.lock().unwrap().sessions[PHONE].ends.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn the_seventeenth_connection_takes_the_place_of_the_one_that_rests_longest() {
        let sessions = Sessions::new(mpsc::unbounded_channel().0, LINGER);
        let mut seats = Vec::new();
        for _ in 0..CONNECTIONS {
            seats.push(sessions.enter(PHONE).unwrap());
            tokio::time::advance(Duration::from_secs(1)).await;
        }
        let is_open = |s: &mut Seat| s.gone.try_recv().is_err_and(|e| e == oneshot::error::TryRecvError::Empty);
        assert!(seats.iter_mut().all(is_open), "sixteen stay");
        // The first is busy, the second has just answered: the third rests longest.
        seats[0].presence().asks();
        seats[1].presence().asks();
        seats[1].presence().rests();
        let more = sessions.enter(PHONE).unwrap();
        let open: Vec<bool> = seats.iter_mut().map(is_open).collect();
        assert_eq!((open[2], open.iter().filter(|o| **o).count()), (false, CONNECTIONS - 1));
        seats.push(more);
        for s in &seats {
            s.presence().asks();
        }
        assert!(sessions.enter(PHONE).is_none(), "no request is cut for a new connection");
        assert!(sessions.enter("d_00000002").is_some(), "another device has its own");
    }
}
