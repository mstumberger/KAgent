//! The failures of a Paired device (remote.md section 8.4): counted in a row and written down, a wait from the third on, and the tenth
//! unpairs it. SECURITY: a request that succeeds ends no count, or a thief could begin again at will.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use kagent_core::audit::remote::RemoteOrigin;
use tokio::sync::watch;

use super::devices::{Device, DeviceFile, Devices, RevokedDevice, Standing};
use super::Remote;

/// From this one on a Step-up waits.
const SLOW_FROM: u32 = 3;
const FIRST_WAIT: TimeDelta = TimeDelta::seconds(2);
const LONGEST_WAIT: TimeDelta = TimeDelta::minutes(5);
/// The one that unpairs.
pub const MOST_FAILURES: u32 = 10;
/// Without a failure for this long the count begins again.
const FORGIVEN: TimeDelta = TimeDelta::hours(24);
/// The revoked devices that are remembered.
const MOST_REVOKED: usize = 50;

impl DeviceFile {
    /// Take a device off the list and remember it and its keys as revoked: its name. `None`: it is not on the list.
    pub fn revoke(&mut self, id: &str, cause: &str, now: DateTime<Utc>) -> Option<String> {
        let at = self.devices.iter().position(|d| d.id == id)?;
        let Device { id, name, tls_key, step_up_key, .. } = self.devices.remove(at);
        self.revoked_keys.extend([tls_key, step_up_key]);
        self.revoked.push(RevokedDevice { id, name: name.clone(), at: now, cause: cause.into() });
        let over = self.revoked.len().saturating_sub(MOST_REVOKED);
        self.revoked.drain(..over);
        Some(name)
    }
}

/// The failures in a row that still count.
fn in_a_row(d: &Device, now: DateTime<Utc>) -> u32 {
    if d.failed_at.is_some_and(|at| now - at < FORGIVEN) {
        d.failures
    } else {
        0
    }
}

impl Devices {
    /// One more failure. `true`: it was the tenth in a row, and the device is off the list. The count is in force also when it could not
    /// be written: a full disk gives nobody more tries.
    fn failed(&self, id: &str, now: DateTime<Utc>) -> bool {
        let counted = self.update_anyway(|f| {
            let d = f.devices.iter_mut().find(|d| d.id == id).ok_or(())?;
            d.failures = in_a_row(d, now) + 1;
            d.failed_at = Some(now);
            // In one change with the count: ten at once unpair it once.
            Ok::<_, ()>(d.failures >= MOST_FAILURES && f.revoke(id, "failures", now).is_some())
        });
        let Ok((out, unwritten)) = counted else { return false };
        if let Some(why) = unwritten {
            tracing::warn!("a failure of a phone was not written down: {why}");
        }
        out
    }

    /// How long a Step-up of this device still waits.
    fn waits(&self, id: &str, now: DateTime<Utc>) -> Option<Duration> {
        let d = self.all().into_iter().find(|d| d.id == id)?;
        let over = in_a_row(&d, now).checked_sub(SLOW_FROM)?;
        let wait = (FIRST_WAIT * 2i32.pow(over.min(16))).min(LONGEST_WAIT);
        // A clock that was set back makes no wait longer than it is.
        let left = (d.failed_at? + wait - now).min(wait);
        left.to_std().ok().filter(|left| !left.is_zero())
    }
}

impl Remote {
    /// A request of this device was answered `machine_only` or its Step-up was wrong.
    pub(super) async fn device_failed(self: &Arc<Self>, origin: &RemoteOrigin, now: DateTime<Utc>) {
        if !self.devices.failed(&origin.device, now) {
            return;
        }
        // A task of its own: the phone that goes away now is out all the same.
        let (remote, origin) = (self.clone(), origin.clone());
        let out = tokio::spawn(async move { remote.is_out(&origin.device, &origin.name, "failures", Some(&origin)).await });
        if out.await.is_err() {
            tracing::warn!("the end of a phone did not end");
        }
    }

    /// How long a Step-up of this device still waits after its failures, a whole second at least.
    pub(super) fn slowed(&self, device: &str, now: DateTime<Utc>) -> Option<u64> {
        self.devices.waits(device, now).map(|left| left.as_secs_f64().ceil() as u64)
    }

    /// A Step-up was accepted: the count begins again.
    pub(super) fn step_up_accepted(&self, device: &str) {
        let clear = self.devices.update(|f| {
            if let Some(d) = f.devices.iter_mut().find(|d| d.id == device) {
                (d.failures, d.failed_at) = (0, None);
            }
            Ok::<_, String>(())
        });
        if let Err(why) = clear {
            tracing::warn!("the failures of a phone were not cleared: {why}");
        }
    }

    /// Ends when a socket of `device` must close: the device is off the list, or `cut` (subscribed before the device was let in) changes.
    pub async fn until_out(self: Arc<Self>, device: String, mut cut: watch::Receiver<()>) {
        let mut left = self.left.subscribe();
        while matches!(self.devices.standing(&device), Standing::Paired { .. }) {
            tokio::select! {
                _ = cut.changed() => return,
                changed = left.changed() => if changed.is_err() { return },
            }
        }
    }
}
