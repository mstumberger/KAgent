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
    /// The open connections; dropping a sender closes its connection.
    connections: HashMap<u64, oneshot::Sender<()>>,
    /// When it ends, while no connection is open.
    ends: Option<Instant>,
}

/// One connection of a device, for as long as this is held.
pub struct Seat {
    sessions: Arc<Sessions>,
    device: String,
    session: String,
    number: u64,
    /// Ends when the daemon wants the device out.
    pub gone: oneshot::Receiver<()>,
}

/// The device behind a connection, and what the connection does now.
pub struct Presence {
    sessions: Arc<Sessions>,
    device: String,
    session: String,
}

impl Presence {
    pub fn device(&self) -> &str {
        &self.device
    }

    /// The id of its Remote session.
    pub fn session(&self) -> &str {
        &self.session
    }

    /// A request begins.
    pub fn asks(&self) {
        if let Some(s) = self.sessions.open.lock().unwrap().sessions.get_mut(&self.device).filter(|s| s.id == self.session) {
            s.requests += 1;
        }
    }

    /// Its answer is over.
    pub fn rests(&self) {}
}

impl Seat {
    pub fn presence(&self) -> Presence {
        Presence { sessions: self.sessions.clone(), device: self.device.clone(), session: self.session.clone() }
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

    /// A connection of `device` was let in.
    pub fn enter(self: &Arc<Self>, device: &str) -> Seat {
        let (close, gone) = oneshot::channel();
        let mut open = self.open.lock().unwrap();
        open.next += 1;
        let number = open.next;
        let s = open.sessions.entry(device.to_string()).or_insert_with(|| {
            let s = Session { id: new_id(), requests: 0, connections: HashMap::new(), ends: None };
            self.tell(device, &s, SessionState::Opened);
            s
        });
        s.connections.insert(number, close);
        s.ends = None;
        Seat { sessions: self.clone(), device: device.into(), session: s.id.clone(), number, gone }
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
        let first = sessions.enter(PHONE);
        let (_, id, state, _) = next(&mut said).unwrap();
        assert!(state == SessionState::Opened && kagent_core::remote::wire::is_short_id(&id, "rs_"));
        let second = sessions.enter(PHONE);
        first.presence().asks();
        second.presence().asks();
        drop((first, second));
        tokio::time::sleep(LINGER - Duration::from_secs(1)).await;
        let third = sessions.enter(PHONE);
        tokio::time::sleep(LINGER * 2).await;
        assert_eq!(next(&mut said), None, "a connection within the minute keeps it");
        drop(third);
        tokio::time::sleep(LINGER + Duration::from_secs(1)).await;
        assert_eq!(next(&mut said), Some((PHONE.into(), id.clone(), SessionState::Closed, 2)));
        let _again = sessions.enter(PHONE);
        assert_ne!(next(&mut said).unwrap().1, id);
        tending.abort();
    }

    #[tokio::test]
    async fn a_dropped_device_loses_every_connection_and_nobody_else_does() {
        let (say, mut said) = mpsc::unbounded_channel();
        let sessions = Sessions::new(say, LINGER);
        let (mut a, mut b, mut other) = (sessions.enter(PHONE), sessions.enter(PHONE), sessions.enter("d_00000002"));
        assert_eq!((sessions.drop_device(PHONE), sessions.drop_device(PHONE)), (2, 0));
        assert!((&mut a.gone).await.is_err() && (&mut b.gone).await.is_err());
        assert!(other.gone.try_recv().is_err_and(|e| e == oneshot::error::TryRecvError::Empty));
        let states: Vec<_> = std::iter::from_fn(|| next(&mut said)).map(|(d, _, s, _)| (d, s)).collect();
        assert_eq!(states.last().unwrap(), &(PHONE.to_string(), SessionState::Closed));
        // The old connections end after the device is in again: the new session keeps its own.
        let mut new = sessions.enter(PHONE);
        drop((a, b));
        assert!(new.gone.try_recv().is_err_and(|e| e == oneshot::error::TryRecvError::Empty));
        assert!(sessions.open.lock().unwrap().sessions[PHONE].ends.is_none());
    }
}
