//! The Gateway's connection to the daemon (remote.md section 6.3), as a seam. Without it nobody is let in: the network listener opens only
//! after `connect` succeeded, and everything closes when `Link::lost` ends.

use async_trait::async_trait;
use kagent_core::remote::{Listen, Mode};
use serde::Serialize;
use tokio::sync::{oneshot, watch};

/// The Gateway key (section 6.1). It is in no log line: `Debug` hides it.
#[derive(Clone)]
pub struct GatewayKey(String);

impl GatewayKey {
    /// `gk_` and 32 bytes in lowercase hex, with at most a line end after it.
    pub fn parse(text: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(text).ok()?.trim_end_matches(['\r', '\n']);
        let hex = text.strip_prefix("gk_")?;
        (hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))).then(|| Self(text.to_string()))
    }

    /// For the `Authorization` header to the daemon, nowhere else.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for GatewayKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GatewayKey(hidden)")
    }
}

/// The first message to the daemon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename = "hello", rename_all = "camelCase")]
pub struct Hello {
    pub version: &'static str,
    pub mode: Mode,
    pub address: String,
    pub port: u16,
    pub advertise: String,
    pub fingerprint: String,
    pub pid: u32,
}

impl Hello {
    pub fn new(listen: &Listen, fingerprint: &str) -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION"),
            mode: listen.mode,
            address: listen.address.to_string(),
            port: listen.port,
            advertise: listen.advertise.clone(),
            fingerprint: fingerprint.to_string(),
            pid: std::process::id(),
        }
    }
}

/// A Paired device as the daemon names it: its id and the fingerprint of its TLS key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub tls_key: String,
}

/// The whole list, replaced at every change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceList {
    pub devices: Vec<Device>,
    pub revoked: Vec<String>,
}

/// A control connection that stands: the daemon took the key and gave the list.
pub struct Link {
    pub devices: watch::Receiver<DeviceList>,
    /// Ends (with a value or because its sender is gone) when the connection is lost.
    pub lost: oneshot::Receiver<()>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlError {
    /// No answer, or one that is not KAgent's: tried again.
    Unreachable,
    /// The daemon does not take the key: the Gateway ends.
    KeyRefused,
}

#[async_trait]
pub trait Control: Send + Sync {
    /// Connect, say hello, and return only when the daemon took the key and sent the device list.
    async fn connect(&self, key: &GatewayKey, hello: &Hello) -> Result<Link, ControlError>;
}

/// The real side until ticket 05 builds it: no daemon ever answers, so the program ends with 26 and no listener was open.
pub struct NotBuilt;

#[async_trait]
impl Control for NotBuilt {
    async fn connect(&self, _: &GatewayKey, _: &Hello) -> Result<Link, ControlError> {
        Err(ControlError::Unreachable)
    }
}
