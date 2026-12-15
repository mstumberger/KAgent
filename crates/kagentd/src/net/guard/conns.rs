//! Live connections on demand (docs/specs/network-guard.md section 11): one read of the router's connection table, bounded in rows
//! and in time. The table can hold a million entries and the REST API ends a request after 60 s, so a read has a limit of its own
//! (20 s), keeps at most 5000 rows and says when it cut. Nothing is stored. Every string is the network's text and is cleaned.

use std::net::IpAddr;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use super::clean;
use crate::net::mikrotik::Router;

pub const MAX_ROWS: usize = 5000;
pub const TIMEOUT: Duration = Duration::from_secs(20);

/// One connection: the originator's side first, as the router's table has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conn {
    pub src: String,
    pub sport: u16,
    pub dst: String,
    pub dport: u16,
    pub proto: String,
    pub orig_bytes: u64,
    pub repl_bytes: u64,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conns {
    pub rows: Vec<Conn>,
    /// How many connections matched; more than `rows.len()` when `cut`.
    pub total: usize,
    pub cut: bool,
    /// Entries the router sent that were not read (an address that is not an address).
    pub unreadable: usize,
}

/// `192.0.2.10:51234` or `[2001:db8::1]:443` -> (address, port). A table entry of a protocol without ports has no `:port`.
pub fn split_addr(s: &str) -> Option<(IpAddr, u16)> {
    let s = s.trim();
    let (host, port) = match s.strip_prefix('[') {
        Some(rest) => {
            let (h, p) = rest.split_once("]:")?;
            (h, p)
        }
        None => s.rsplit_once(':').unwrap_or((s, "0")),
    };
    Some((host.parse().ok()?, port.parse().ok()?))
}

fn num(e: &Value, k: &str) -> u64 {
    e.get(k).and_then(|v| v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64())).unwrap_or(0)
}

/// The rows of the router's answer that involve `device` (any address when `None`), at most `MAX_ROWS`.
pub fn parse(v: &Value, device: Option<IpAddr>) -> Conns {
    let mut out = Conns::default();
    let text = |e: &Value, k: &str| clean::line(e.get(k).and_then(Value::as_str).unwrap_or(""), clean::OTHER);
    for e in v.as_array().into_iter().flatten() {
        let (Some((src, sport)), Some((dst, dport))) = (split_addr(&text(e, "src-address")), split_addr(&text(e, "dst-address"))) else {
            out.unreadable += 1;
            continue;
        };
        if device.is_some_and(|d| d != src && d != dst) {
            continue;
        }
        out.total += 1;
        if out.rows.len() < MAX_ROWS {
            out.rows.push(Conn { src: src.to_string(), sport, dst: dst.to_string(), dport, proto: text(e, "protocol"), orig_bytes: num(e, "orig-bytes"), repl_bytes: num(e, "repl-bytes"), state: text(e, "tcp-state") });
        }
    }
    out.cut = out.total > out.rows.len();
    out
}

/// One bounded read. `limit` is `TIMEOUT` outside the tests. The answer for a slow router is a sentence, never "no connections".
pub async fn fetch(router: &Router, device: Option<IpAddr>, limit: Duration) -> Result<Conns, String> {
    let props = [(".proplist", "src-address,dst-address,protocol,orig-bytes,repl-bytes,tcp-state")];
    match router.get_within("/ip/firewall/connection", &props, limit).await {
        Ok(v) => Ok(parse(&v, device)),
        Err(e) => {
            let why = format!("{e:#}");
            Err(if why.contains("did not answer within") {
                format!("{why} while reading its connection table (a table with very many entries is slow to send); nothing was shown. Ask again later or ask about one device")
            } else {
                format!("the router's connection table could not be read: {why}")
            })
        }
    }
}
