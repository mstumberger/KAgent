//! KAgent's read-back of a change of the network guard (docs/specs/network-guard.md section 13.4): the exact words of what will run,
//! built from the validated target and the expiry KAgent renders, never from the model's text. It is the call's summary (its card and
//! its spoken question), and it says whether the voice may confirm it at all: one address, one device with a plain name, else a card.

use std::net::IpAddr;

use serde_json::Value;

use super::clean::{line, HOST};
use super::targets::{self, Prefix};
use super::{limits, view};
use crate::net::Net;

/// What KAgent reads back for one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadBack {
    /// "block 203.0.113.9 at the router for 1 hour".
    pub summary: String,
    /// The voice may confirm it (section 13.4, points 1 to 3; the owner's naming and the mode are checked by the live path).
    pub sayable: bool,
    /// The verb of the on-screen sentence: block, unblock, quarantine, release.
    pub verb: &'static str,
    /// The address as rendered, and the device's names, for the owner's own naming (section 13.5).
    pub address: String,
    pub names: Vec<String>,
}

/// The words of answering a device name may not hold (it would be said in the question; `live/approve.rs`).
const ANSWER_WORDS: [&str; 24] = [
    "yes", "yeah", "yep", "ok", "okay", "sure", "no", "nope", "approve", "approved", "allow", "confirm", "confirmed", "proceed", "deny", "cancel", "stop", "ja", "ne", "potrdi",
    "potrjujem", "potrjeno", "odobri", "dovoli",
];

/// A device name that may be said: letters, digits, `-`, `_`, `.`, at most 32, a letter in it, not an address, no word of answering.
pub fn plain_name(name: &str) -> bool {
    let ok_chars = !name.is_empty() && name.chars().count() <= 32 && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    let words = name.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect::<Vec<_>>();
    ok_chars && name.chars().any(|c| c.is_ascii_alphabetic()) && name.parse::<IpAddr>().is_err() && !words.iter().any(|w| ANSWER_WORDS.contains(&w.as_str()))
}

/// Seconds as said: "1 hour", "1 hour 30 minutes", "2 days".
pub fn spoken(secs: u64) -> String {
    let mut parts = Vec::new();
    let mut left = secs;
    for (unit, name) in [(86_400, "day"), (3600, "hour"), (60, "minute")] {
        if left >= unit {
            let n = left / unit;
            parts.push(format!("{n} {name}{}", if n == 1 { "" } else { "s" }));
            left %= unit;
        }
    }
    if parts.is_empty() {
        format!("{secs} seconds")
    } else {
        parts.join(" ")
    }
}

fn minutes(input: &Value) -> Result<Option<i64>, String> {
    match input.get("minutes") {
        None | Some(Value::Null) => Ok(None),
        Some(m) => m.as_i64().map(Some).ok_or_else(|| "minutes must be a whole number".to_string()),
    }
}

/// The device behind an address or a name: its address, and its names (the owner's, then the host name), cleaned.
fn device(net: &Net, key: &str) -> Result<(IpAddr, Vec<String>), String> {
    let ip = view::resolve(net, key)?;
    let rec = view::devices(net).as_array().into_iter().flatten().find(|d| d["ip"] == ip.to_string().as_str()).cloned();
    let names = rec.map(|d| [&d["name"], &d["hostname"]].iter().filter_map(|v| v.as_str()).filter(|n| !n.is_empty()).map(String::from).collect()).unwrap_or_default();
    Ok((ip, names))
}

/// The read-back of a call of `tool`, or `Err` with the reason it is refused before anything is asked (the switch, the target, the
/// expiry; section 13.4). `None` for a tool that is not a change of the guard.
pub fn of(net: &Net, tool: &str, input: &Value) -> Option<Result<ReadBack, String>> {
    matches!(tool, "router_block_ip" | "router_unblock_ip" | "network_quarantine" | "network_release").then(|| build(net, tool, input))
}

fn build(net: &Net, tool: &str, input: &Value) -> Result<ReadBack, String> {
    let text = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let cfg = net.guard.config();
    match tool {
        "router_block_ip" | "router_unblock_ip" => {
            let block = tool == "router_block_ip";
            if block {
                limits::kill_switch(&cfg)?;
            }
            let target = Prefix::parse(&text("address"))?;
            if block {
                targets::check_built_in(&target)?;
                targets::check_width(&target)?;
            }
            let one = target.len == full_len(&target.addr);
            let address = if one { target.addr.to_string() } else { target.render() };
            let summary = if block {
                let timeout = input.get("timeout").and_then(Value::as_str);
                let secs = limits::expiry(minutes(input)?, timeout, &cfg)?;
                format!("block {address} at the router for {}", spoken(secs))
            } else {
                format!("unblock {address} at the router")
            };
            Ok(ReadBack { summary, sayable: one, verb: if block { "block" } else { "unblock" }, address, names: Vec::new() })
        }
        "network_quarantine" | "network_release" => {
            let quarantine = tool == "network_quarantine";
            if quarantine {
                limits::kill_switch(&cfg)?;
            }
            let key = text("device");
            let found = device(net, &key);
            let (address, names, known) = match &found {
                Ok((ip, names)) => (ip.to_string(), names.clone(), true),
                // An unknown or ambiguous name: the card says what the call was given, cleaned; never said out loud.
                Err(_) => (line(&key, HOST), Vec::new(), false),
            };
            let name = names.first().cloned().unwrap_or_default();
            let sayable = known && (name.is_empty() || plain_name(&name)) && !(key.parse::<IpAddr>().is_err() && name.is_empty());
            let who = match (known, name.is_empty()) {
                (false, _) => format!("the device named '{address}' (not exactly one device)"),
                (true, true) => format!("the device at {address}"),
                (true, false) => format!("the device \"{}\" at {address}", line(&name, HOST)),
            };
            let summary = if quarantine {
                let secs = limits::expiry(minutes(input)?, None, &cfg)?;
                format!("quarantine {who} for {}", spoken(secs))
            } else {
                format!("release {who} from quarantine")
            };
            Ok(ReadBack { summary, sayable, verb: if quarantine { "quarantine" } else { "release" }, address, names })
        }
        other => Err(format!("{other} is no change of the network guard")),
    }
}

/// A guard change's assessment: KAgent's read-back is its summary (the card and the spoken question), `guard_action` is set, and
/// a call that cannot be read back exactly is `unsayable` (a card and a click from voice). A call refused before asking keeps the
/// tool's own summary: it never reaches a question.
pub fn mark(a: &mut kagent_core::tool::CallAssessment, net: &Net, tool: &str, input: &Value) {
    a.guard_action = true;
    match of(net, tool, input) {
        Some(Ok(rb)) => {
            a.summary = rb.summary;
            a.unsayable = !rb.sayable;
        }
        _ => a.unsayable = true,
    }
}

fn full_len(ip: &IpAddr) -> u8 {
    if ip.is_ipv4() {
        32
    } else {
        128
    }
}

#[cfg(test)]
#[path = "readback_tests.rs"]
mod tests;
