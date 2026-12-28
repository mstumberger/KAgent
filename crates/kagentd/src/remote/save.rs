//! A change of `settings.remote` by the owner's window (remote.md section 3.2): checked as the Gateway checks it, then saved, then applied.
//! What the check refuses is not saved.

use std::sync::Arc;

use kagent_core::protocol::AgentEvent;
use kagent_core::remote::{check, Around, Mode, Refusal, RemoteSection, KEY};
use serde_json::{json, Map, Value};

use super::{section, unit, Remote};
use crate::settings::merge_patch;

#[derive(Debug, PartialEq, Eq)]
pub enum NotSaved {
    /// The settings are not right: the sentence.
    Refused(String),
    /// They could not be written.
    Failed(String),
}

fn refused(why: Refusal) -> NotSaved {
    NotSaved::Refused(why.to_string())
}

/// Every value of the section by its key, `push.enabled` for the ones below.
fn flat(section: &RemoteSection) -> Map<String, Value> {
    let mut out = Map::new();
    if let Ok(Value::Object(keys)) = serde_json::to_value(section) {
        for (key, value) in keys {
            match value {
                Value::Object(below) => out.extend(below.into_iter().map(|(k, v)| (format!("{key}.{k}"), v))),
                value => drop(out.insert(key, value)),
            }
        }
    }
    out
}

impl Remote {
    /// Save a part of `settings.remote`. `true`: the Gateway must start again (`apply_unit`); one that runs with what changed is cut off now.
    pub fn save(&self, patch: Value) -> Result<bool, NotSaved> {
        if !patch.is_object() {
            return Err(NotSaved::Refused("the body is a part of the remote-access settings: an object".into()));
        }
        let (before, after) = {
            let mut settings = self.settings.write().unwrap();
            // A section that cannot be read is replaced as a whole: the owner repairs it from the page.
            let before = section(&settings).unwrap_or_default();
            let mut whole = serde_json::to_value(&before).map_err(|e| NotSaved::Failed(e.to_string()))?;
            merge_patch(&mut whole, &patch);
            let after = RemoteSection::from_value(whole).map_err(refused)?;
            match check(&after, Around::of_this_process()) {
                Ok(_) if !self.key.exists() => return Err(refused(Refusal::NoKey)),
                Ok(_) | Err(Refusal::Off) => {}
                Err(why) => return Err(refused(why)),
            }
            let value = serde_json::to_value(&after).map_err(|e| NotSaved::Failed(e.to_string()))?;
            let old = settings.extra.insert(KEY.into(), value);
            if let Err(e) = settings.save(&self.settings_file) {
                match old {
                    Some(old) => settings.extra.insert(KEY.into(), old),
                    None => settings.extra.remove(KEY),
                };
                return Err(NotSaved::Failed(format!("the settings were not saved: {e:#}")));
            }
            (before, after)
        };
        self.after_settings();
        // Push is the daemon's own work: the Gateway does not read it.
        let gateways = |s: &RemoteSection| RemoteSection { push: Default::default(), ..s.clone() };
        let other = gateways(&before) != gateways(&after);
        if other {
            self.cut_off();
        }
        let old = flat(&before);
        let changed: Vec<String> = flat(&after).into_iter().filter(|(k, v)| old.get(k) != Some(v)).map(|(k, _)| k).collect();
        self.note(json!({"event": "settings", "mode": after.mode, "address": after.address, "port": after.port, "changed": changed}));
        let _ = self.events.send(AgentEvent::RemoteChanged);
        // Saving the same again is how the owner tries again after a failure.
        Ok(other || self.gateway().is_none())
    }

    /// Make systemd run the Gateway as the settings say; a failure is kept for the page (`GET /api/remote`).
    pub async fn apply_unit(self: &Arc<Self>) {
        let Some(unit) = self.unit.clone() else { return };
        let on = super::mode(&self.settings.read().unwrap()) != Mode::Off;
        let done = tokio::task::spawn_blocking(move || unit::apply(unit.as_ref(), on)).await.unwrap_or_else(|_| Err("systemctl was not asked".into()));
        if let Err(why) = &done {
            tracing::warn!("the Gateway's unit: {why}");
        }
        *self.unit_failed.lock().unwrap() = done.err();
        let _ = self.events.send(AgentEvent::RemoteChanged);
    }
}
