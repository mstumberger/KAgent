//! The Gateway's connection to the daemon (remote.md section 6.3), as a seam: `daemon.rs` is the real one. Without it nobody is let in: the network listener opens only
//! after `connect` succeeded, and everything closes when `Link::lost` ends.

use std::net::IpAddr;

use async_trait::async_trait;
use hyper::body::Bytes;
use hyper::StatusCode;
use kagent_core::remote::wire::{DeviceList, Hello, ToDaemon, ToGateway};
use kagent_core::remote::Listen;
use tokio::sync::{mpsc, oneshot, watch};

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

/// What this Gateway says of itself.
pub fn hello(listen: &Listen, fingerprint: &str) -> Hello {
    Hello {
        version: env!("CARGO_PKG_VERSION").into(),
        mode: listen.mode,
        address: listen.address.to_string(),
        port: listen.port,
        advertise: listen.advertise.clone(),
        fingerprint: fingerprint.to_string(),
        pid: std::process::id(),
    }
}

/// A control connection that stands: the daemon took the key and gave the list.
pub struct Link {
    /// Always the daemon's current list.
    pub devices: watch::Receiver<DeviceList>,
    /// What else the daemon says: pairing opens or closes, a device is dropped.
    pub orders: mpsc::UnboundedReceiver<ToGateway>,
    /// What the Gateway tells the daemon.
    pub say: mpsc::UnboundedSender<ToDaemon>,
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

    /// Pass a phone's pairing request on (section 7.3): the daemon's status and body.
    async fn pair(&self, key: &GatewayKey, body: Bytes, source: IpAddr) -> Result<(StatusCode, Bytes), ControlError>;
}
