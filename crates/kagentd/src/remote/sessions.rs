//! The Remote sessions the Gateway tells of (remote.md section 8.1): which Paired device is connected now, the audit lines, and when a
//! device was last seen.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

use chrono::Utc;
use kagent_core::protocol::AgentEvent;
use kagent_core::remote::wire::{is_device_id, is_short_id, SessionState};
use serde_json::{json, Value};

use super::devices::Standing;
use super::Remote;

/// By device id: one at a time each.
#[derive(Default)]
pub struct Sessions {
    open: Mutex<HashMap<String, Open>>,
}

struct Open {
    id: String,
    name: String,
    since: Instant,
}

impl Remote {
    /// The Gateway's word on a session. One of a device that is not paired is not written down: nothing of it is known here.
    pub(super) fn session(&self, device: &str, id: &str, state: SessionState, requests: u64) {
        if !is_device_id(device) || !is_short_id(id, "rs_") {
            return tracing::warn!("the Gateway named a Remote session that is none");
        }
        match state {
            SessionState::Opened => {
                let Standing::Paired { name } = self.devices.standing(device) else {
                    return tracing::warn!("the Gateway named a session of {device}, which is not paired");
                };
                self.seen(device);
                let before = self.sessions.open.lock().unwrap().insert(device.into(), Open { id: id.into(), name: name.clone(), since: Instant::now() });
                if let Some(before) = before {
                    self.session_ended(device, &before, None);
                }
                self.note(json!({"event": "sessionOpened", "device": {"id": device, "name": name}, "remoteSession": id}));
            }
            SessionState::Closed => {
                let ended = {
                    let mut open = self.sessions.open.lock().unwrap();
                    match open.get(device) {
                        Some(o) if o.id == id => open.remove(device),
                        _ => None,
                    }
                };
                let Some(ended) = ended else { return };
                self.seen(device);
                self.session_ended(device, &ended, Some(requests));
            }
        }
        let _ = self.events.send(AgentEvent::RemoteChanged);
    }

    /// `requests`: `None` when the Gateway went away before it said.
    fn session_ended(&self, device: &str, o: &Open, requests: Option<u64>) {
        self.note(json!({"event": "sessionClosed", "device": {"id": device, "name": o.name}, "remoteSession": o.id, "requests": requests, "seconds": o.since.elapsed().as_secs()}));
    }

    /// A phone began to download the app (section 8.5). Only of a session that is open: its name is known then.
    pub(super) fn apk_download(&self, device: &str, id: &str, version_code: u32, bytes: u64) {
        let name = self.sessions.open.lock().unwrap().get(device).filter(|o| o.id == id).map(|o| o.name.clone());
        let Some(name) = name else { return tracing::warn!("the Gateway named a download of no open Remote session") };
        self.note(json!({"event": "apkDownload", "device": {"id": device, "name": name}, "remoteSession": id, "versionCode": version_code, "bytes": bytes}));
    }

    /// The Gateway is gone, and every connection with it.
    pub(super) fn sessions_lost(&self) {
        let all = std::mem::take(&mut *self.sessions.open.lock().unwrap());
        for (device, o) in &all {
            self.session_ended(device, o, None);
        }
    }

    fn seen(&self, device: &str) {
        if let Err(why) = self.devices.seen(device, Utc::now()) {
            tracing::warn!("when a phone was last seen could not be written: {why}");
        }
    }

    /// `devices` of the view. `this`: the device that asks, when one does.
    pub fn devices_view(&self, this: Option<&str>) -> Vec<Value> {
        let connected: Vec<String> = self.sessions.open.lock().unwrap().keys().cloned().collect();
        let entry = |d: super::devices::Device| {
            json!({"id": d.id, "name": d.name, "pairedAt": d.paired_at, "lastSeen": d.last_seen, "connected": connected.contains(&d.id), "failures": d.failures,
                "push": d.push.is_some(), "thisDevice": this == Some(d.id.as_str())})
        };
        self.devices.all().into_iter().map(entry).collect()
    }
}
