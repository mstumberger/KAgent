//! On and off by itself (mail-watch.md section 2 rule 11, security work): the switch changes `enabled` and nothing else, so a phone never
//! sends the whole form back. On names the revision of the watch the owner looked at; off needs nothing and always stops the connection.

use kagent_core::workflow::event::sha256_hex;
use serde_json::Value;

use super::again::UNSIGNED;
use super::service::{ended, MailWatches, NEEDS, NOT_THERE};
use super::store::{bare, Refusal};
use super::Watch;

pub const BODY: &str = "the body is {\"enabled\": false}, or {\"enabled\": true, \"revision\": \"...\"} with the revision the list gave, and nothing else";
pub const STALE: &str = "the watch was changed somewhere else in the meantime, so it was not switched on. Look at it as it is now, then switch it on again.";
pub const STOPPED: &str = "the change could not be saved: the watch is stopped now, but it will start again with KAgent";

/// What the owner asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Switch {
    Off,
    /// With the revision of the watch as the owner saw it.
    On(String),
}

/// The revision of a watch: what is stored about it, without its signature, and whether that signature holds.
pub fn revision(watch: &Watch) -> String {
    let mut text = b"KAgent mail watch revision v1\n".to_vec();
    text.extend(serde_json::to_vec(&(bare(watch), &watch.problem)).unwrap_or_default());
    sha256_hex(&text)
}

/// Whether the owner saw the watch as it is.
pub fn same(watch: &Watch, seen: &str) -> Result<(), Refusal> {
    match revision(watch) == seen {
        true => Ok(()),
        false => Err(Refusal::Stale(STALE.into())),
    }
}

/// The body of the route. It is read from the same JSON value as the class of the request (`remote/class.rs`), so both see the same keys.
pub fn asked(body: &Value) -> Result<Switch, Refusal> {
    let bad = || Refusal::Invalid(BODY.into());
    let fields = body.as_object().ok_or_else(bad)?;
    match (fields.get("enabled"), fields.get("revision"), fields.len()) {
        (Some(Value::Bool(false)), None, 1) => Ok(Switch::Off),
        (Some(Value::Bool(true)), Some(Value::String(seen)), 2) if seen.len() == 64 && seen.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) => Ok(Switch::On(seen.clone())),
        _ => Err(bad()),
    }
}

impl MailWatches {
    pub async fn switch(&self, id: &str, to: Switch) -> Result<Watch, Refusal> {
        match &to {
            Switch::Off => self.switch_off(id).await,
            Switch::On(seen) => self.switch_on(id, seen, &to).await,
        }
    }

    /// The connection ends first and the file is written after, both under the lock of the connections: no save comes between, and a file
    /// that cannot be written leaves the watch stopped. The answer comes when the connection has ended.
    async fn switch_off(&self, id: &str) -> Result<Watch, Refusal> {
        let (done, old) = {
            let mut running = self.running.lock().unwrap();
            let old = running.remove(id);
            if let Some(old) = &old {
                old.abort();
            }
            (self.store.switch(id, &Switch::Off), old)
        };
        ended(old).await;
        match done {
            Ok((watch, changed)) => {
                if changed {
                    self.change_line(id, "switched off");
                }
                Ok(watch)
            }
            Err(Refusal::Failed(why)) => {
                tracing::warn!(watch = %id, "the watch was stopped, but that it is off could not be saved: {why}");
                self.change_line(id, "stopped, not saved");
                Err(Refusal::Failed(STOPPED.into()))
            }
            Err(other) => Err(other),
        }
    }

    async fn switch_on(&self, id: &str, seen: &str, to: &Switch) -> Result<Watch, Refusal> {
        let watch = self.store.get(id).ok_or_else(|| Refusal::NotFound(NOT_THERE.into()))?;
        same(&watch, seen)?;
        if watch.problem.is_some() {
            return Err(Refusal::Conflict(UNSIGNED.into()));
        }
        if !watch.enabled && !self.ready(&watch).await {
            return Err(Refusal::Conflict(NEEDS.into()));
        }
        // Asking for the password took time: the store compares the revision again, under the lock it writes under.
        let (watch, changed) = self.saved(id, |running| {
            self.begin_anew(running, id)?;
            let (watch, changed) = self.store.switch(id, to)?;
            // One that is on already keeps its connection; it has none when switching it off could not be saved, or when it ended by
            // itself after refused logins.
            Ok(((watch, changed), changed || !super::service::follows(running, id)))
        })
        .await?;
        if changed {
            self.change_line(id, "switched on");
        }
        Ok(watch)
    }
}
