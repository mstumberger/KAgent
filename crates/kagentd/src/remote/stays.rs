//! Which Paired devices may be here now (remote.md section 10.1). A request holds the `Stay` of its device while its handler runs. A revoke
//! ends the stay after the list on disk says so, then waits for the handlers that were running: they were dropped, or they had finished.
//!
//! SECURITY: a stay is taken, and only then the list is read (`authenticate`). A revoke writes the list first and ends the stay then. So a
//! request finds the list without its device, or holds a stay that ends; there is no third way.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kagent_core::audit::remote::Stay;
use tokio::sync::{OwnedRwLockReadGuard, RwLock};
use tokio::time::timeout;

/// Handlers are dropped at their next await; one that does not get there in this time is not waited for.
const LEAVING: Duration = Duration::from_millis(500);

#[derive(Default, Clone)]
struct Here {
    stay: Stay,
    /// Read by every handler that runs for the device.
    running: Arc<RwLock<()>>,
}

#[derive(Default)]
pub struct Stays(Mutex<HashMap<String, Here>>);

/// Held while a handler runs for a device.
pub struct Running {
    _guard: OwnedRwLockReadGuard<()>,
}

/// Devices whose stay is over, and the handlers that may still run.
pub struct Ended(Vec<Arc<RwLock<()>>>);

impl Stays {
    pub fn of(&self, device: &str) -> Stay {
        self.0.lock().unwrap().entry(device.to_string()).or_default().stay.clone()
    }

    /// A handler begins. `None`: the device is out.
    pub fn enter(&self, device: &str, stay: &Stay) -> Option<Running> {
        // Under the lock `end` takes: a handler is refused here, or `end` finds it.
        let all = self.0.lock().unwrap();
        let here = all.get(device).filter(|_| !stay.is_over())?;
        Some(Running { _guard: here.running.clone().try_read_owned().ok()? })
    }

    /// The device is off the list: its stay is over.
    pub fn end(&self, device: &str) -> Ended {
        let mut all = self.0.lock().unwrap();
        Self::over(all.remove(device).into_iter())
    }

    /// The Gateway key ended: nobody stays. A device that comes with a new key begins a new stay.
    pub fn end_all(&self) -> Ended {
        let mut all = self.0.lock().unwrap();
        Self::over(all.drain().map(|(_, h)| h))
    }

    fn over(gone: impl Iterator<Item = Here>) -> Ended {
        let end = |h: Here| {
            h.stay.end();
            h.running
        };
        Ended(gone.map(end).collect())
    }
}

impl Ended {
    /// Wait until none of their handlers runs any more.
    pub async fn left(self) {
        let all = async {
            for running in &self.0 {
                drop(running.write().await);
            }
        };
        if timeout(LEAVING, all).await.is_err() {
            tracing::warn!("a request of a phone that is out still runs");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_end_is_seen_by_who_was_here_and_waits_for_what_ran() {
        let stays = Stays::default();
        let (a, b) = (stays.of("a"), stays.of("b"));
        let running = stays.enter("a", &a).unwrap();
        let ended = stays.end("a");
        assert!(a.is_over() && !b.is_over());
        assert!(stays.enter("a", &a).is_none(), "with the stay that is over nothing begins");
        let left = tokio::spawn(ended.left());
        tokio::task::yield_now().await;
        assert!(!left.is_finished());
        drop(running);
        left.await.unwrap();
        stays.end_all();
        assert!(b.is_over() && !stays.of("b").is_over(), "a new key, a new stay");
    }

    #[tokio::test(start_paused = true)]
    async fn a_handler_that_does_not_leave_holds_nobody_up() {
        let stays = Stays::default();
        let _running = stays.enter("a", &stays.of("a")).unwrap();
        stays.end("a").left().await;
    }
}
