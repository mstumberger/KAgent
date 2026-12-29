//! Revoke (remote.md section 10): one Paired device is out, or with the Gateway key every one. One path for the owner's click, another phone
//! and the tenth failure. SECURITY: the list on disk first, then everything that is open, then the work. A step that fails stops none of
//! the steps after it, and nobody who goes away in the middle leaves it half done: it runs in a task of its own.

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use futures::future::BoxFuture;
use kagent_core::audit::remote::{RemoteOrigin, Stay};
use kagent_core::protocol::AgentEvent;
use kagent_core::remote::wire::ToGateway;
use serde_json::json;
use tokio::sync::broadcast::Receiver;
use tokio::time::timeout;

use super::devices::Standing;
use super::failures::MOST_FAILURES;
use super::Remote;

/// The Gateway says within this time that the connections of a device are closed, or it is cut off itself.
const CONFIRM: Duration = Duration::from_secs(1);
/// A device that revokes itself keeps its connection for its answer; this long at most, while its work is stopped.
const OWN_ANSWER: Duration = Duration::from_millis(500);
const UNCONFIRMED: &str = "the Gateway did not say that a revoked phone is out";

/// Whose work is stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whose {
    Device(String),
    Every,
}

impl Whose {
    /// Work that `by` started.
    pub fn is(&self, by: Option<&RemoteOrigin>) -> bool {
        by.is_some_and(|by| match self {
            Self::Device(id) => by.device == *id,
            Self::Every => true,
        })
    }
}

/// How much work was stopped (section 10.2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stopped {
    pub turns: usize,
    pub runs: usize,
}

/// The work of the daemon that a device can start.
pub trait Work: Send + Sync {
    /// Stop what runs and was started by `whose`, and forget its socket tickets.
    fn stop<'a>(&'a self, whose: &'a Whose) -> BoxFuture<'a, Stopped>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum NotRevoked {
    /// No Paired device has this id.
    Unknown,
    /// The phone that asked is out itself.
    AskerIsOut,
    /// It is out, and the list on disk does not say so.
    NotWritten(String),
}

impl From<String> for NotRevoked {
    fn from(why: String) -> Self {
        Self::NotWritten(why)
    }
}

/// Why a device is out, as the list and the audit log say it.
fn cause(by: Option<&RemoteOrigin>) -> String {
    by.map_or_else(|| "window".into(), |by| format!("device:{}", by.device))
}

impl Remote {
    /// Whom a revoke asks to stop the work; before this is set there is none.
    pub fn works_through(&self, work: Arc<dyn Work>) {
        let _ = self.work.set(work);
    }

    /// The stay of a device that is Paired and has a Gateway to come through; `None`: it is out.
    pub fn stay_of(&self, device: &str) -> Option<Stay> {
        // The stay first, the list then (stays.rs).
        let stay = self.stays.of(device);
        (self.key.exists() && matches!(self.devices.standing(device), Standing::Paired { .. })).then_some(stay)
    }

    async fn stop_work(&self, whose: &Whose) -> Stopped {
        match self.work.get() {
            Some(work) => work.stop(whose).await,
            None => Stopped::default(),
        }
    }

    /// Take a device out. `by`: the phone that asks, `None` for the window.
    pub async fn revoke_device(self: &Arc<Self>, id: String, by: Option<RemoteOrigin>) -> Result<Stopped, NotRevoked> {
        let remote = self.clone();
        let done = tokio::spawn(async move {
            let cause = cause(by.as_ref());
            // The asker is judged under the lock of the list: of two phones that revoke each other at once, one does.
            let (name, unwritten) = remote.devices.update_anyway(|f| {
                if by.as_ref().is_some_and(|by| by.stay.is_over() || !f.devices.iter().any(|d| d.id == by.device)) {
                    return Err(NotRevoked::AskerIsOut);
                }
                f.revoke(&id, &cause, Utc::now()).ok_or(NotRevoked::Unknown)
            })?;
            let stopped = remote.is_out(&id, &name, &cause, by.as_ref()).await;
            unwritten.map_or(Ok(stopped), |why| Err(NotRevoked::NotWritten(why)))
        });
        done.await.unwrap_or_else(|_| Err(NotRevoked::NotWritten("the revoke did not end".into())))
    }

    /// End all remote access. `None`: there was no key.
    pub async fn revoke_key(self: &Arc<Self>) -> Result<Option<Stopped>, String> {
        if !self.key.exists() {
            return Ok(None);
        }
        let remote = self.clone();
        let done = tokio::spawn(async move {
            let gone = remote.key.revoke();
            // The key first: who came with it holds a stay that ends here, and nobody comes with it any more.
            let ended = remote.stays.end_all();
            remote.key_changed();
            ended.left().await;
            let stopped = remote.stop_work(&Whose::Every).await;
            remote.note(json!({"event": "keyRevoked", "stoppedTurns": stopped.turns, "stoppedRuns": stopped.runs}));
            gone.map(|()| Some(stopped))
        });
        done.await.unwrap_or_else(|_| Err("the end of the key was cut off".into()))
    }

    /// The device was just taken off the list: everything after that, in the order of section 10.1. `by`: the phone that did it.
    pub(super) async fn is_out(self: &Arc<Self>, id: &str, name: &str, cause: &str, by: Option<&RemoteOrigin>) -> Stopped {
        let ended = self.stays.end(id);
        self.left.send_replace(());
        let whose = Whose::Device(id.into());
        self.challenges.forget(&whose);
        let work = async {
            ended.left().await;
            self.stop_work(&whose).await
        };
        let itself = by.is_some_and(|by| by.device == id);
        let stopped = if itself {
            // Its answer goes out on a connection the Gateway is about to close. Every other request of it is refused already.
            tokio::pin!(work);
            let quick = timeout(OWN_ANSWER, &mut work).await;
            self.drop_device(id);
            match quick {
                Ok(stopped) => stopped,
                Err(_) => work.await,
            }
        } else {
            self.drop_device(id);
            work.await
        };
        self.note(json!({"event": "revoked", "device": {"id": id, "name": name}, "cause": cause, "stoppedTurns": stopped.turns, "stoppedRuns": stopped.runs}));
        let _ = self.events.send(AgentEvent::RemoteChanged);
        let text = match by {
            None => return stopped,
            Some(_) if cause == "failures" => format!("The phone {name} was unpaired after {MOST_FAILURES} refused requests in a row. If it is yours, pair it again in Settings -> Remote access -> Paired devices."),
            Some(_) if itself => format!("The phone {name} ended its own remote access."),
            Some(by) => format!("The phone {name} was revoked from the phone {}.", by.name),
        };
        let _ = self.events.send(AgentEvent::keyed_notice("warn", text, format!("remote:unpaired:{id}")));
        stopped
    }

    /// The Gateway gets the new list and closes every connection of the device. One that does not say so in time is cut off: then nobody is in.
    fn drop_device(self: &Arc<Self>, id: &str) {
        let said = self.dropped.subscribe();
        self.send_devices();
        let Some(gateway) = self.tell_gateway(ToGateway::Drop { device: id.into() }) else { return };
        let (remote, id) = (self.clone(), id.to_string());
        tokio::spawn(async move {
            if timeout(CONFIRM, says(said, &id)).await != Ok(true) {
                remote.detach(Some(gateway), UNCONFIRMED);
            }
        });
    }
}

/// Wait for the word that `id` is out. `false`: it can not come any more, or words were missed.
async fn says(mut said: Receiver<String>, id: &str) -> bool {
    loop {
        match said.recv().await {
            Ok(device) if device == id => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
}
