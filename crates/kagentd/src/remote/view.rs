//! `GET /api/remote` (api.md section 34, `RemoteView`): what the page and the app show of remote access. No key, hash, code, public key,
//! credential or push address is in it. The addresses of this machine's interfaces go to the window only, never to a Paired device.

use std::sync::Arc;

use kagent_core::remote::{suggest, Around, Refusal};
use serde_json::{json, Value};

use super::devices::MAX_DEVICES;
use super::unit::{self, Last};
use super::{section, Remote};

/// The Gateway without a control connection: its state, status and sentence.
fn absent(state: &str, status: Option<u8>, sentence: Option<String>) -> Value {
    json!({"state": state, "status": status, "sentence": sentence, "address": null, "port": null, "fingerprint": null, "version": null, "since": null})
}

impl Remote {
    async fn gateway_view(self: &Arc<Self>) -> Value {
        if let Some(g) = self.gateway() {
            return json!({"state": "running", "status": null, "sentence": null, "address": g.hello.address, "port": g.hello.port, "fingerprint": g.hello.fingerprint, "version": g.hello.version, "since": g.since});
        }
        let listen = match self.listens() {
            Ok(listen) => listen,
            Err(Refusal::Off) => return absent("off", None, None),
            Err(why) => return absent("refused", Some(why.status()), Some(why.to_string())),
        };
        if !self.key.exists() {
            return absent("refused", Some(Refusal::NoKey.status()), Some(Refusal::NoKey.to_string()));
        }
        if let Some(why) = self.unit_failed.lock().unwrap().clone() {
            return absent("refused", None, Some(why));
        }
        let last = match self.unit.clone() {
            Some(unit) => tokio::task::spawn_blocking(move || unit::last(unit.as_ref())).await.unwrap_or(Last::Unknown),
            None => Last::Unknown,
        };
        let say = |status: u8| (status != 0).then(|| unit::sentence(status, &listen, Around::of_this_process().daemon_port));
        match last {
            Last::Ended(0) => absent("lost", Some(0), Some("the Gateway was stopped".into())),
            Last::Ended(status) => absent("refused", Some(status), say(status)),
            Last::Going(0) => absent("starting", None, None),
            Last::Going(status) => absent("starting", Some(status), say(status)),
            Last::Unknown => absent("lost", None, Some("the Gateway is not connected".into())),
        }
    }

    pub async fn view(self: &Arc<Self>) -> Value {
        self.view_for(None).await
    }

    /// `this`: the Paired device that asks, when one does.
    pub async fn view_for(self: &Arc<Self>, this: Option<&str>) -> Value {
        let gateway = self.gateway_view().await;
        // A section that cannot be read shows the defaults; `gateway` says why it is off.
        let settings = section(&self.settings.read().unwrap()).unwrap_or_default();
        let (pairing, stopped) = self.pairing_view();
        let mut view = json!({
            "settings": settings,
            "key": {"issued": self.key.exists(), "issuedAt": self.key.issued_at()},
            "gateway": gateway,
            "devices": self.devices_view(this),
            "pairing": pairing,
            "pairingStopped": stopped,
            "push": {"credential": false, "lastError": null},
            "limits": {"devices": MAX_DEVICES},
        });
        // What the form is filled with before the first Save (remote.md section 6.5).
        if this.is_none() {
            view["candidates"] = json!(suggest::of_this_machine());
        }
        view
    }
}
