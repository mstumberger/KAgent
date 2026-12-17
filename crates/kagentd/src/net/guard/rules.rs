//! The detection rules of the network guard (docs/specs/network-guard.md section 10, alerts.md section 5.1). Pure: the 5-minute
//! traffic, the DNS names, the trusted list and the active blocks go in, `Hit`s come out. A flow rule only alerts, never acts (S-22):
//! UDP flows can be spoofed from the LAN. The trusted list is checked first (O1).

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::Duration;

use super::clean;
use super::dnsnames::{pool_match, under};
use super::settings::DetectionConfig;
use super::targets::Prefix;
use crate::net::flows::{is_lan, Flow};
use crate::net::store::{attribute, Agg};
use crate::watch::{Hit, Severity};

const MIB: u64 = 1024 * 1024;
const DAY: i64 = 86400;

/// Bytes a LAN device sent out to a public address in one bucket: (device, remote) -> bytes. `Agg` sums both directions, so an upload
/// needs its own count.
pub type Uploads = HashMap<(String, String), u64>;

/// A public address: not a LAN, loopback, multicast, unspecified or documentation-excluded one (documentation ranges ARE public here,
/// the tests use them as such, as the never-block set does).
pub fn is_public(ip: &IpAddr) -> bool {
    !is_lan(ip) && !ip.is_loopback() && !ip.is_multicast() && !ip.is_unspecified()
}

/// Count a flow whose source is the LAN device and whose destination is public.
pub fn add_upload(up: &mut Uploads, f: &Flow) {
    if let Some((dev, remote)) = attribute(f) {
        if dev == f.src && is_public(&remote) {
            *up.entry((dev.to_string(), remote.to_string())).or_default() += f.bytes;
        }
    }
}

/// The owner's trusted list (S-26: edited from N6): addresses and prefixes, and names (a name and everything under it).
#[derive(Debug, Default, Clone)]
pub struct Trusted {
    addrs: Vec<Prefix>,
    names: Vec<String>,
}

impl Trusted {
    pub fn new(values: &[String]) -> Self {
        let mut t = Self::default();
        for v in values {
            match Prefix::parse(v) {
                Ok(p) => t.addrs.push(p),
                Err(_) if super::settings::valid_name(v) => t.names.push(v.to_lowercase()),
                Err(_) => {}
            }
        }
        t
    }

    pub fn addr(&self, ip: &str) -> bool {
        ip.parse::<IpAddr>().is_ok_and(|ip| self.addrs.iter().any(|p| p.contains(ip)))
    }

    pub fn name(&self, name: &str) -> bool {
        self.names.iter().any(|d| under(name, d))
    }
}

/// What the rules look at besides the traffic.
pub struct Inputs<'a> {
    pub cfg: &'a DetectionConfig,
    pub trusted: &'a Trusted,
    /// The DNS names of an address (the router's cache).
    pub names: &'a dyn Fn(&str) -> Vec<String>,
    /// The active KAgent blocks: target and when it was made.
    pub blocks: &'a [(Prefix, i64)],
    /// When the device was first seen talking to this /24 (made now when it is new): `(device, net) -> first_seen`.
    pub dest_first_seen: &'a dyn Fn(&str, &str) -> i64,
    /// The host name of a LAN address, already cleaned, or empty.
    pub host: &'a dyn Fn(&str) -> String,
}

fn on(cfg: &DetectionConfig, rule: &str) -> bool {
    !cfg.disabled.iter().any(|d| d == rule)
}

fn net_of(ip: &str) -> String {
    match ip.parse::<IpAddr>() {
        Ok(IpAddr::V4(v)) => {
            let o = v.octets();
            format!("{}.{}.{}.0/24", o[0], o[1], o[2])
        }
        Ok(IpAddr::V6(v)) => {
            let s = v.segments();
            format!("{:x}:{:x}:{:x}::/48", s[0], s[1], s[2])
        }
        Err(_) => ip.to_string(),
    }
}

fn who(dev: &str, inp: &Inputs) -> String {
    let h = (inp.host)(dev);
    if h.is_empty() {
        dev.to_string()
    } else {
        format!("'{h}' ({dev})")
    }
}

/// How long the same finding is not said again, in hours.
fn cooldown_hours(rule: &str) -> u64 {
    if rule == "guard-block-leak" { 1 } else { 6 }
}

fn hit(rule: &'static str, key: String, severity: Severity, title: String, cause: &str, evidence: String, proposal: &str) -> Hit {
    Hit { rule, key, severity, title, cause: cause.into(), evidence, proposal: proposal.into(), threshold: None, cooldown: Duration::from_secs(cooldown_hours(rule) * 3600) }
}

const BUTTONS: &str = "Block 1 h or Quarantine 1 h are your choice in the Network view; KAgent never does either by itself. Find out what the device is first (network_device)";

/// The rules over one completed bucket. `bucket` is its start, in seconds.
pub fn flow_hits(agg: &Agg, uploads: &Uploads, bucket: i64, inp: &Inputs) -> Vec<Hit> {
    let mut out = Vec::new();
    let mut names_of: HashMap<&str, Vec<String>> = HashMap::new();
    let mut ports_done: std::collections::HashSet<(&str, &str)> = Default::default();
    // Sorted, so that the hits (and the tests) do not depend on the map's order.
    let mut rows: Vec<_> = agg.iter().collect();
    rows.sort_by(|a, b| a.0.cmp(b.0));
    for ((dev, remote, port, proto), (bytes, _)) in rows {
        let Ok(rip) = remote.parse::<IpAddr>() else { continue };
        if !is_public(&rip) || inp.trusted.addr(dev) || inp.trusted.addr(remote) {
            continue;
        }
        let names = names_of.entry(remote.as_str()).or_insert_with(|| (inp.names)(remote));
        if names.iter().any(|n| inp.trusted.name(n)) {
            continue;
        }
        let pool = names.iter().find_map(|n| pool_match(n, &inp.cfg.pool_domains).map(|p| (n.clone(), p.to_string())));
        let shown = names.first().map(|n| format!(" ({})", clean::line(n, clean::DNS))).unwrap_or_default();
        if on(inp.cfg, "guard-block-leak") {
            if let Some((p, _)) = inp.blocks.iter().find(|(p, created)| p.contains(rip) && bucket >= *created) {
                out.push(hit("guard-block-leak", format!("leak:{remote}"), Severity::Review, format!("{} still talks to {remote}{shown}, which KAgent blocked", who(dev, inp)), "traffic to an address with an active KAgent block was seen after the block was made", format!("{dev} -> {remote}:{port}, {bytes} B in 5 minutes; block {}", p.render()), "the router's drop rule for kagent-block may be missing, disabled, or the traffic is fast-tracked: check the setup lines (Network view, Status); this is an alert only"));
            }
        }
        if let Some((name, p)) = &pool {
            if on(inp.cfg, "guard-pool-dns") {
                let name = clean::line(name, clean::DNS);
                out.push(hit("guard-pool-dns", format!("pool:{dev}:{name}"), Severity::High, format!("{} is talking to a mining pool: {name}", who(dev, inp)), &format!("the address {remote} has a router DNS cache name under '{p}'"), format!("{dev} -> {remote}:{port} ({name}), {bytes} B in 5 minutes"), BUTTONS));
            }
        }
        if *proto == 6 && inp.cfg.mining_ports.contains(&u32::from(*port)) && on(inp.cfg, "guard-mining-port") && ports_done.insert((dev.as_str(), remote.as_str())) {
            let sev = if pool.is_some() { Severity::High } else { Severity::Review };
            let by_name = pool.as_ref().map(|(n, _)| format!(" ({})", clean::line(n, clean::DNS))).unwrap_or_default();
            out.push(hit("guard-mining-port", format!("mine:{dev}"), sev, format!("{} connected to {remote}:{port}{by_name}, a port miners use", who(dev, inp)), "a LAN device talks to a public address on a mining port", format!("{dev} -> {remote}:{port} tcp, {bytes} B in 5 minutes{shown}"), BUTTONS));
        }
    }
    if on(inp.cfg, "guard-upload-new-dest") {
        // Per device and /24: the uploads of the bucket added up, with the remotes they went to.
        let mut per: HashMap<(String, String), (u64, Vec<&str>)> = HashMap::new();
        for ((dev, remote), b) in uploads {
            let e = per.entry((dev.clone(), net_of(remote))).or_default();
            e.0 += b;
            e.1.push(remote);
        }
        let mut per: Vec<_> = per.into_iter().collect();
        per.sort_by(|a, b| a.0.cmp(&b.0));
        for ((dev, net), (b, remotes)) in per {
            if b <= u64::from(inp.cfg.upload_mib) * MIB || inp.trusted.addr(&dev) || remotes.iter().any(|r| inp.trusted.addr(r) || (inp.names)(r).iter().any(|n| inp.trusted.name(n))) {
                continue;
            }
            // A destination first seen in the last 24 hours (this call also notes it).
            if bucket - (inp.dest_first_seen)(&dev, &net) >= DAY {
                continue;
            }
            out.push(hit("guard-upload-new-dest", format!("up:{dev}:{net}"), Severity::Review, format!("{} sent {} MiB to {net}, a destination new in the last 24 hours", who(&dev, inp), b / MIB), "a large upload to a network this device had not talked to before", format!("{dev} -> {net}: {} MiB in 5 minutes, more than the limit of {} MiB", b / MIB, inp.cfg.upload_mib), BUTTONS));
        }
    }
    out
}
