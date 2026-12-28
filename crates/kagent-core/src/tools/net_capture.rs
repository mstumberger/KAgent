//! net_capture (network-guard.md section 24, priv-ops.md section 9): this PC's own DNS questions or connections (and what it forwards) for a few seconds,
//! captured by the root helper. The daemon never opens a packet socket (S-28); it asks the helper, reads the answer again as untrusted
//! (`net_capture_read`) and fences it. A root action that is always `unsayable`: it asks in every mode, by voice a click answers it
//! (in `full` the owner's plain spoken yes to KAgent's summary, voice.md section 12, 2026-12-16), and from places nobody watches it is
//! refused before any card.

use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

pub use super::net_capture_read::{read, Capture, FENCE};
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};

pub const NAME: &str = "net_capture";
pub const DEFAULT_SECONDS: u64 = 10;
pub const MAX_SECONDS: u64 = 30;
/// Records shown to the model; the owner's card shows them all.
const SHOWN: usize = 200;

/// The interface names of `/sys/class/net`, sorted.
pub fn interfaces() -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir("/sys/class/net").map(|rd| rd.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect()).unwrap_or_default();
    out.sort();
    out
}

/// The interface of the default route (`/proc/net/route`: destination `00000000`).
pub fn default_interface() -> Option<String> {
    default_in(&std::fs::read_to_string("/proc/net/route").ok()?)
}

fn default_in(table: &str) -> Option<String> {
    table.lines().skip(1).find_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        (f.len() > 2 && f[1] == "00000000").then(|| f[0].to_string())
    })
}

/// The request for the helper, or the sentence of a refusal (nothing is sent). `ifaces` are the names the kernel lists.
pub fn request(input: &Value, ifaces: &[String], default_iface: Option<String>) -> Result<Value, String> {
    let kind = match input.get("kind").and_then(Value::as_str) {
        Some(k @ ("dns" | "conns")) => k,
        _ => return Err("kind must be dns (the names this PC asks for) or conns (its connections)".into()),
    };
    let seconds = match input.get("seconds") {
        None | Some(Value::Null) => DEFAULT_SECONDS,
        Some(v) => match v.as_u64() {
            Some(s) if (1..=MAX_SECONDS).contains(&s) => s,
            _ => return Err("seconds must be a whole number from 1 to 30".into()),
        },
    };
    let iface = match input.get("iface").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        Some(i) => i.to_string(),
        None => default_iface.ok_or("this PC has no default route: name the interface (iface)")?,
    };
    if !ifaces.contains(&iface) {
        return Err(format!("no interface named {}; this PC has: {}", super::net_capture_read::clean_iface(&iface), ifaces.join(", ")));
    }
    Ok(json!({"op": NAME, "iface": iface, "seconds": seconds, "kind": kind}))
}

/// The sentence of a helper that does not know the op (network-guard.md section 24.5), with the commands the owner runs himself.
pub fn older_helper_sentence() -> String {
    let cmds = super::privinfo::owner_commands(&super::privinfo::source_dir());
    let lines: Vec<&str> = cmds["reinstall"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    format!(
        "not done: the installed root helper is older than this KAgent and cannot capture (it has no net_capture). The owner reinstalls it himself with these commands (Settings -> General -> Root access shows the same; KAgent never runs them):\n{}\nTell him that in one sentence; do not call it again and do not ask him to confirm it again: confirming cannot help.",
        lines.join("\n")
    )
}

/// Whether the helper's refusal means it does not know the op.
pub fn is_older(code: Option<&str>, message: Option<&str>) -> bool {
    code == Some("invalid_input") && message.is_some_and(|m| m.starts_with("unknown variant `net_capture`"))
}

/// One line of the helper's refusal or failure: its words are cut and cleaned, never trusted.
fn one_line(text: &str) -> String {
    text.chars().filter(|c| !crate::safety::hidden_char(*c) || *c == ' ').take(300).map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// Run the capture through the helper: the request was checked by `request`. `Err` is the sentence for the caller.
pub async fn run(ctx: &ToolContext, op: &Value) -> Result<Capture, String> {
    let services = ctx.services().map_err(|e| format!("{e:#}"))?;
    let seconds = op["seconds"].as_u64().unwrap_or(DEFAULT_SECONDS);
    let mut big = ctx.clone();
    // The answer holds up to 5000 records; the helper ends itself at `seconds` (and its alarm at `seconds + 5`).
    big.max_output_bytes = big.max_output_bytes.max(1024 * 1024);
    big.timeout = Duration::from_secs(seconds + 20);
    let r = services.priv_client.call(&big, op).await.map_err(|e| one_line(&format!("{e:#}")))?;
    if !r.ok {
        if is_older(r.code.as_deref(), r.message.as_deref()) {
            return Err(older_helper_sentence());
        }
        return Err(format!("the root helper refused or failed ({}): {}", one_line(r.code.as_deref().unwrap_or("")), one_line(r.message.as_deref().unwrap_or(""))));
    }
    Ok(read(r.capture.as_ref().unwrap_or(&Value::Null)))
}

pub struct NetCapture {
    contract: ToolContract,
}

impl NetCapture {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                NAME,
                "Capture THIS PC's own network traffic and what it forwards (Docker, virtual machines, a hotspot) for 1-30 seconds through the root helper (asks every time, only the owner's click answers): kind dns = the DNS names it asks for and which server, kind conns = its connections (addresses, ports, bytes and packets each way). Metadata only, never content; other devices are not seen (use network_device and dns_queries for them).",
                json!({"type":"object","required":["kind"],"properties":{
                    "kind":{"type":"string","enum":["dns","conns"]},
                    "seconds":{"type":"integer","description":"1-30, default 10"},
                    "iface":{"type":"string","description":"network interface; default: the one of the default route"}
                }}),
            )
            .mutating(SideEffect::Network, Risk::Medium)
            .privileged()
            .timeout(55_000, 60_000),
        }
    }
}

impl Default for NetCapture {
    fn default() -> Self {
        Self::new()
    }
}

/// What every call of the tool is: a root action that only a click answers by voice (network-guard.md section 24.4).
pub fn assessment(contract: &ToolContract, input: &Value) -> CallAssessment {
    let kind = if input.get("kind").and_then(Value::as_str) == Some("dns") { "the DNS names" } else { "the connections" };
    let secs = input.get("seconds").and_then(Value::as_u64).unwrap_or(DEFAULT_SECONDS);
    let iface = input.get("iface").and_then(Value::as_str).map(super::net_capture_read::clean_iface).unwrap_or_else(|| "the default interface".into());
    let mut a = CallAssessment::from_contract(contract, format!("capture {kind} of this PC on {iface} for {secs} s (root helper, metadata only)"), NAME.into());
    a.needs_approval = true;
    a.always_ask = true;
    a.privileged = true;
    a.root_action = true;
    a.unsayable = true;
    a.kagent_says = true;
    a.concurrency_safe = false;
    a.timeout_ms = Some((secs.clamp(1, MAX_SECONDS) + 25) * 1000);
    a
}

#[async_trait]
impl Tool for NetCapture {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        assessment(&self.contract, input)
    }
    /// Before any card or spoken question: a bad request, or a helper that cannot capture.
    async fn precheck(&self, input: &Value, ctx: &ToolContext) -> Option<String> {
        if let Err(why) = request(input, &interfaces(), default_interface()) {
            return Some(format!("not done: {why}"));
        }
        match super::privinfo::helper_state(ctx).await {
            s if s.older() => Some(older_helper_sentence()),
            super::privinfo::HelperState::Known { ops, .. } if !ops.iter().any(|o| o == NAME) => Some(older_helper_sentence()),
            _ => None,
        }
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let op = match request(&input, &interfaces(), default_interface()) {
            Ok(op) => op,
            Err(why) => return Ok(ToolOutput::error(format!("not done: {why}"))),
        };
        Ok(match run(&ctx, &op).await {
            Ok(c) => ToolOutput::ok(c.text(SHOWN)),
            Err(why) => ToolOutput::error(why),
        })
    }
}

/// The daemon never captures (S-28): none of these words may appear in its sources, outside this list and the test that reads it.
pub fn packet_socket_words() -> Vec<String> {
    // Written in pieces, so this file does not hold the words it forbids.
    [("AF_", "PACKET"), ("PF_", "PACKET"), ("SOCK_", "RAW"), ("ETH_P_", "ALL"), ("CAP_NET_", "RAW"), ("libp", "cap"), ("pca", "p::"), ("sockaddr_", "ll")]
        .iter()
        .map(|(a, b)| format!("{a}{b}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_route_and_the_request() {
        let table = "Iface\tDestination\tGateway\tFlags\nwlp3s0\t0058A8C0\t00000000\t0001\nwlp3s0\t00000000\t0158A8C0\t0003\n";
        assert_eq!(default_in(table).as_deref(), Some("wlp3s0"));
        let ifaces = vec!["lo".to_string(), "wlp3s0".to_string()];
        let ok = request(&json!({"kind": "dns"}), &ifaces, Some("wlp3s0".into())).unwrap();
        assert_eq!(ok, json!({"op": "net_capture", "iface": "wlp3s0", "seconds": 10, "kind": "dns"}));
        for bad in [json!({}), json!({"kind": "all"}), json!({"kind": "dns", "seconds": 0}), json!({"kind": "dns", "seconds": 31}), json!({"kind": "dns", "seconds": "5"}), json!({"kind": "dns", "iface": "eth0"}), json!({"kind": "dns", "iface": "../lo"})] {
            assert!(request(&bad, &ifaces, Some("wlp3s0".into())).is_err(), "{bad}");
        }
        assert!(request(&json!({"kind": "conns"}), &ifaces, None).is_err(), "no default route and no interface");
    }
}
