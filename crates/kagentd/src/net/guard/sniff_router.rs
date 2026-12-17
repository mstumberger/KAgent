//! The router's side of a DNS session (docs/specs/network-guard.md sections 23.2 to 23.4): read the sniffer, set it for one device,
//! start, stop, switch the stream off, and tell KAgent's own sniffer from the owner's. Every write goes through `Router::write` and its
//! allowlist; the router's answer is data. The REST shape of `/tool/sniffer` is from documentation, not verified on a router.

use std::net::IpAddr;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::tzsp::PORT;
use crate::net::allow::{restore_field, SNIFF_FIELDS};
use crate::net::mikrotik::Router;

/// What KAgent wrote before its first write of a session (`<data>/netguard-sniffer.json`, 0600): the session, and the owner's own sniffer
/// settings as they were read before the start, written back at every end.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    pub device: String,
    pub pc: String,
    pub started: i64,
    pub until: i64,
    #[serde(default)]
    pub saved: Map<String, Value>,
}

impl Marker {
    pub fn read(path: &Path) -> Option<Marker> {
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn write(&self, path: &Path) -> anyhow::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
        f.write_all(serde_json::to_string(self)?.as_bytes())?;
        f.sync_all()?;
        Ok(())
    }
}

/// The sniffer's settings as the router answers them (one record, or a list of one).
pub fn record(v: &Value) -> Value {
    match v {
        Value::Array(a) => a.first().cloned().unwrap_or(Value::Null),
        other => other.clone(),
    }
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn yes(v: &Value, k: &str) -> bool {
    match v.get(k) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s == "true" || s == "yes",
        _ => false,
    }
}

pub fn running(v: &Value) -> bool {
    yes(v, "running")
}

/// KAgent's own sniffer: the marker exists AND the router's settings are what KAgent set (section 23.4). A sniffer the owner set up
/// himself never matches, so it is never touched.
pub fn is_ours(v: &Value, m: &Marker) -> bool {
    let server = text(v, "streaming-server");
    let port = text(v, "filter-port").split(',').map(str::trim).any(|p| p == "53" || p == "dns");
    let ips: Vec<&str> = text(v, "filter-ip-address").split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    let device = ips.len() == 1 && (ips[0] == m.device || ips[0] == format!("{}/32", m.device));
    (server == m.pc || server == format!("{}:{PORT}", m.pc)) && port && device
}

pub async fn read(router: &Router) -> anyhow::Result<Value> {
    Ok(record(&router.get("/tool/sniffer").await?))
}

/// The five fields of section 23.2: this device's DNS port, streamed to this PC.
pub async fn set_session(router: &Router, device: IpAddr, pc: IpAddr) -> anyhow::Result<Value> {
    router.write("POST", "/tool/sniffer/set", json!({"filter-ip-address": format!("{device}/32"), "filter-port": "53", "streaming-enabled": "yes", "streaming-server": pc.to_string(), "filter-stream": "yes"})).await
}

/// The owner's five fields before a session, in the form `set` takes back (`yes` and `no` for the switches). A field the allowlist would
/// not write back (a stream server outside the LAN) is left out, and the stream is then switched off rather than pointed elsewhere.
pub fn saved(v: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    for k in SNIFF_FIELDS {
        let switch = k == "streaming-enabled" || k == "filter-stream";
        let s = match v.get(k) {
            Some(Value::Bool(b)) if switch => (if *b { "yes" } else { "no" }).to_string(),
            Some(Value::String(s)) if switch && (s == "true" || s == "false") => (if s == "true" { "yes" } else { "no" }).to_string(),
            Some(Value::String(s)) => s.clone(),
            _ => continue,
        };
        if restore_field(k, &s) {
            out.insert(k.into(), Value::String(s));
        }
    }
    // The stream always goes back as off, also when the owner had it on (section 23.3): a restore never turns a stream on.
    out.insert("streaming-enabled".into(), json!("no"));
    out
}

/// Write the owner's settings back with the stream off. A map that is empty, or damaged in any field (a marker edited on disk): none of
/// it is written, only the stream is switched off.
pub async fn restore(router: &Router, saved: &Map<String, Value>) -> anyhow::Result<Value> {
    if !crate::net::allow::restore_ok(saved) {
        return streaming_off(router).await;
    }
    router.write("POST", "/tool/sniffer/set", Value::Object(saved.clone())).await
}

pub async fn start(router: &Router) -> anyhow::Result<Value> {
    router.write("POST", "/tool/sniffer/start", json!({})).await
}

pub async fn stop(router: &Router) -> anyhow::Result<Value> {
    router.write("POST", "/tool/sniffer/stop", json!({})).await
}

pub async fn streaming_off(router: &Router) -> anyhow::Result<Value> {
    router.write("POST", "/tool/sniffer/set", json!({"streaming-enabled": "no"})).await
}

/// This PC's address toward the router: the local address the system picks for a UDP socket connected to it. Connecting a UDP socket
/// sends nothing.
pub fn local_toward(router: IpAddr) -> Result<IpAddr, String> {
    let any: IpAddr = if router.is_ipv4() { [0, 0, 0, 0].into() } else { std::net::Ipv6Addr::UNSPECIFIED.into() };
    let s = std::net::UdpSocket::bind((any, 0)).map_err(|e| format!("no local socket ({e})"))?;
    s.connect((router, PORT)).map_err(|e| format!("this PC has no route to the router ({e})"))?;
    Ok(s.local_addr().map_err(|e| e.to_string())?.ip())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From documentation, not recorded: the sniffer's settings with the names of the MikroTik manual.
    #[test]
    fn kagents_own_sniffer_is_told_from_the_owners() {
        let m = Marker { device: "192.168.88.20".into(), pc: "192.168.88.10".into(), started: 1, until: 2, ..Default::default() };
        let mine = json!({"running": "true", "streaming-enabled": "true", "streaming-server": "192.168.88.10", "filter-port": "dns", "filter-ip-address": "192.168.88.20/32"});
        assert!(is_ours(&mine, &m) && running(&mine));
        assert!(is_ours(&json!({"streaming-server": "192.168.88.10:37008", "filter-port": "53", "filter-ip-address": "192.168.88.20"}), &m));
        for theirs in [
            json!({"streaming-server": "192.168.88.99", "filter-port": "53", "filter-ip-address": "192.168.88.20/32"}),
            json!({"streaming-server": "192.168.88.10", "filter-port": "443", "filter-ip-address": "192.168.88.20/32"}),
            json!({"streaming-server": "192.168.88.10", "filter-port": "53", "filter-ip-address": "192.168.88.20/32,192.168.88.21/32"}),
            json!({"streaming-server": "192.168.88.10", "filter-port": "53", "filter-ip-address": ""}),
            json!(null),
        ] {
            assert!(!is_ours(&theirs, &m), "{theirs}");
        }
        assert_eq!(record(&json!([{"running": "false"}]))["running"], "false");
        assert!(!running(&json!({"running": "false"})) && running(&json!({"running": true})));
        // What is kept to write back: switches as yes and no, a stream server outside the LAN never.
        let kept = saved(&json!({"streaming-enabled": "true", "streaming-server": "192.168.88.99", "filter-port": "443", "filter-ip-address": "", "filter-stream": false, "running": "true"}));
        // The stream always goes back as off, also when the owner had it on.
        assert_eq!(Value::Object(kept), json!({"streaming-enabled": "no", "streaming-server": "192.168.88.99", "filter-port": "443", "filter-ip-address": "", "filter-stream": "no"}));
        let kept = saved(&json!({"streaming-enabled": "true", "streaming-server": "203.0.113.5", "filter-port": "53"}));
        assert_eq!(Value::Object(kept), json!({"streaming-enabled": "no", "filter-port": "53"}));
    }
}
