//! The messages of the control connection between the Gateway and the daemon (remote.md section 6.3), in one place so that both programs
//! read what the other writes. JSON, one message per WebSocket text frame. A message with an unknown type or field is refused.

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::Mode;

/// The most bytes of one message.
pub const MOST: usize = 64 * 1024;
/// Each side sends a ping this often.
pub const PING: Duration = Duration::from_secs(5);
/// Nothing heard from the other side for this long: the connection is lost.
pub const SILENCE: Duration = Duration::from_secs(10);

/// The first message to the daemon: with which settings the Gateway runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Hello {
    pub version: String,
    pub mode: Mode,
    pub address: String,
    pub port: u16,
    pub advertise: String,
    /// What a phone pins (section 5.4).
    pub fingerprint: String,
    pub pid: u32,
}

/// A Paired device as the door needs it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceKey {
    pub id: String,
    /// Its TLS key: base64url of the SubjectPublicKeyInfo.
    pub tls_key: String,
}

/// The whole list, sent again at every change.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceList {
    pub devices: Vec<DeviceKey>,
    pub revoked: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionState {
    Opened,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum ToDaemon {
    Hello(Hello),
    /// The pairing listener opened, closed, or could not open.
    PairingState {
        open: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    Dropped {
        device: String,
        connections: u32,
    },
    RemoteSession {
        device: String,
        id: String,
        state: SessionState,
        requests: u64,
        at: DateTime<Utc>,
    },
    /// A download of the app's APK began; `id`: the Remote session, `bytes`: how much was asked for.
    ApkDownload {
        device: String,
        id: String,
        version_code: u32,
        bytes: u64,
    },
    /// Handshakes that were refused since the last such message, from how many different addresses.
    RefusedHandshakes {
        count: u64,
        sources: u32,
        since: DateTime<Utc>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum ToGateway {
    Devices(DeviceList),
    Pairing {
        open: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<DateTime<Utc>>,
    },
    Drop {
        device: String,
    },
}

/// `<prefix><8 lowercase hex>`: `d_` a Paired device, `rs_` a Remote session.
pub fn is_short_id(value: &str, prefix: &str) -> bool {
    value.strip_prefix(prefix).is_some_and(|h| h.len() == 8 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

/// `d_<8 hex>`.
pub fn is_device_id(id: &str) -> bool {
    is_short_id(id, "d_")
}

/// base64url without padding, of this many characters.
pub fn is_base64url(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// The characters of a fingerprint: a SHA-256 in base64url.
pub const FINGERPRINT: usize = 43;

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_messages_are_those_of_the_table() {
        let hello = Hello { version: "1".into(), mode: Mode::Lan, address: "192.168.1.5".into(), port: 7443, advertise: "192.168.1.5".into(), fingerprint: "f".into(), pid: 7 };
        let at: DateTime<Utc> = "2027-01-10T19:02:11Z".parse().unwrap();
        for (message, want) in [
            (ToDaemon::Hello(hello), json!({"type": "hello", "version": "1", "mode": "lan", "address": "192.168.1.5", "port": 7443, "advertise": "192.168.1.5", "fingerprint": "f", "pid": 7})),
            (ToDaemon::PairingState { open: true, error: None }, json!({"type": "pairingState", "open": true})),
            (ToDaemon::PairingState { open: false, error: Some("in use".into()) }, json!({"type": "pairingState", "open": false, "error": "in use"})),
            (ToDaemon::Dropped { device: "d_00000001".into(), connections: 2 }, json!({"type": "dropped", "device": "d_00000001", "connections": 2})),
            (
                ToDaemon::RemoteSession { device: "d_00000001".into(), id: "rs_00000001".into(), state: SessionState::Closed, requests: 3, at },
                json!({"type": "remoteSession", "device": "d_00000001", "id": "rs_00000001", "state": "closed", "requests": 3, "at": "2027-01-10T19:02:11Z"}),
            ),
            (
                ToDaemon::ApkDownload { device: "d_00000001".into(), id: "rs_00000001".into(), version_code: 7, bytes: 9 },
                json!({"type": "apkDownload", "device": "d_00000001", "id": "rs_00000001", "versionCode": 7, "bytes": 9}),
            ),
            (ToDaemon::RefusedHandshakes { count: 4, sources: 1, since: at }, json!({"type": "refusedHandshakes", "count": 4, "sources": 1, "since": "2027-01-10T19:02:11Z"})),
        ] {
            assert_eq!(serde_json::to_value(&message).unwrap(), want);
            assert_eq!(serde_json::from_value::<ToDaemon>(want).unwrap(), message);
        }
        for (message, want) in [
            (
                ToGateway::Devices(DeviceList { devices: vec![DeviceKey { id: "d_00000001".into(), tls_key: "k".into() }], revoked: vec!["d_00000002".into()] }),
                json!({"type": "devices", "devices": [{"id": "d_00000001", "tlsKey": "k"}], "revoked": ["d_00000002"]}),
            ),
            (ToGateway::Pairing { open: true, until: Some(at) }, json!({"type": "pairing", "open": true, "until": "2027-01-10T19:02:11Z"})),
            (ToGateway::Pairing { open: false, until: None }, json!({"type": "pairing", "open": false})),
            (ToGateway::Drop { device: "d_00000001".into() }, json!({"type": "drop", "device": "d_00000001"})),
        ] {
            assert_eq!(serde_json::to_value(&message).unwrap(), want);
            assert_eq!(serde_json::from_value::<ToGateway>(want).unwrap(), message);
        }
    }

    #[test]
    fn a_message_that_is_not_in_the_table_is_refused() {
        for bad in [json!({"type": "devices", "devices": []}), json!({"type": "devices", "devices": [], "revoked": [], "all": true}), json!({"type": "open"}), json!({"type": "drop"}), json!([]), json!({})] {
            assert!(serde_json::from_value::<ToGateway>(bad.clone()).is_err(), "{bad}");
        }
        assert!(serde_json::from_value::<ToDaemon>(json!({"type": "pairingState", "open": true, "code": "x"})).is_err());
    }

    #[test]
    fn ids_and_base64_are_judged_by_their_shape() {
        assert!(is_device_id("d_0a1b2c3d") && is_short_id("rs_0a1b2c3d", "rs_"));
        for bad in ["", "d_", "d_0a1b2c3", "d_0A1B2C3D", "d_0a1b2c3d ", "rs_0a1b2c3d", "0a1b2c3d"] {
            assert!(!is_device_id(bad), "{bad}");
        }
        assert!(is_base64url("aZ-_", 4) && !is_base64url("aZ+/", 4) && !is_base64url("aZ==", 4) && !is_base64url("aZ-", 4));
    }
}
