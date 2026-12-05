//! Block targets (docs/specs/network-guard.md section 4): parsing and normalising, the never-block set, the prefix limit. Pure
//! functions over the router's facts and this PC's facts; the reads that gather them are at the end.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde_json::Value;

/// An address or a prefix, normalised to its network (`203.0.113.77/24` is `203.0.113.0/24`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefix {
    pub addr: IpAddr,
    pub len: u8,
}

fn full(ip: &IpAddr) -> u8 {
    if ip.is_ipv4() {
        32
    } else {
        128
    }
}

fn masked(ip: IpAddr, len: u8) -> IpAddr {
    match ip {
        IpAddr::V4(a) => {
            let m = if len == 0 { 0 } else { u32::MAX << (32 - len as u32) };
            IpAddr::V4(Ipv4Addr::from(u32::from(a) & m))
        }
        IpAddr::V6(a) => {
            let m = if len == 0 { 0 } else { u128::MAX << (128 - len as u32) };
            IpAddr::V6(Ipv6Addr::from(u128::from(a) & m))
        }
    }
}

/// IPv4-mapped IPv6 (`::ffff:192.0.2.1`) is read as IPv4.
fn plain(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    }
}

impl Prefix {
    /// Only hex digits, `.`, `:` and `/`; anything else (`1.2.3.4&list=x`, a host name, a space) is refused before any request.
    pub fn parse(s: &str) -> Result<Prefix, String> {
        let s = s.trim();
        if s.is_empty() || s.len() > 49 || !s.chars().all(|c| c.is_ascii_hexdigit() || ".:/".contains(c)) {
            return Err("the target must be one IP address or a prefix like 203.0.113.0/24, nothing else".into());
        }
        let (ip, len) = match s.split_once('/') {
            None => (s, None),
            Some((ip, len)) => (ip, Some(len)),
        };
        let mut addr: IpAddr = ip.parse().map_err(|_| format!("'{s}' is not an IP address"))?;
        let mapped = matches!(addr, IpAddr::V6(v6) if v6.to_ipv4_mapped().is_some());
        let max = full(&addr);
        let mut len = match len {
            None => max,
            Some(l) => l.parse::<u8>().ok().filter(|l| *l <= max).ok_or_else(|| format!("'{s}' has a wrong prefix length"))?,
        };
        if mapped {
            addr = plain(addr);
            len = len.saturating_sub(96);
        }
        Ok(Prefix { addr: masked(addr, len), len })
    }

    pub fn of(ip: IpAddr) -> Prefix {
        let ip = plain(ip);
        Prefix { addr: ip, len: full(&ip) }
    }

    /// One address is written without `/32` or `/128`, as the router lists it.
    pub fn render(&self) -> String {
        if self.len == full(&self.addr) {
            self.addr.to_string()
        } else {
            format!("{}/{}", self.addr, self.len)
        }
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        let ip = plain(ip);
        ip.is_ipv4() == self.addr.is_ipv4() && masked(ip, self.len) == self.addr
    }

    /// The two share at least one address.
    pub fn overlaps(&self, other: &Prefix) -> bool {
        self.contains(other.addr) || other.contains(self.addr)
    }
}

/// Private, shared, loopback, link-local, multicast, broadcast and reserved ranges (S-03, O5, O6). A LAN device is quarantined, never
/// put on `kagent-block`, whose raw drop would cut it off entirely.
const BUILT_IN: &[&str] = &[
    "0.0.0.0/8", "10.0.0.0/8", "100.64.0.0/10", "127.0.0.0/8", "169.254.0.0/16", "172.16.0.0/12", "192.168.0.0/16", "224.0.0.0/4", "240.0.0.0/4",
    "::/128", "::1/128", "fc00::/7", "fe80::/10", "ff00::/8",
];

/// What the never-block check knows (network-guard.md section 4.2).
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub router: Vec<IpAddr>,
    pub gateways: Vec<IpAddr>,
    pub dns: Vec<IpAddr>,
    pub local: Vec<IpAddr>,
    pub resolvers: Vec<IpAddr>,
    /// The router host and the honeypot set in Settings -> Network.
    pub configured: Vec<IpAddr>,
    /// The owner's never-block list.
    pub owner: Vec<Prefix>,
}

/// The prefix limit (S-04): at most /24 (IPv4) or /48 (IPv6).
pub fn check_width(p: &Prefix) -> Result<(), String> {
    let min = if p.addr.is_ipv4() { 24 } else { 48 };
    if p.len < min {
        return Err(format!("{} is too wide: at most /24 (IPv4) or /48 (IPv6) is blocked at once", p.render()));
    }
    Ok(())
}

/// The built-in part of the never-block set, which needs no router.
pub fn check_built_in(p: &Prefix) -> Result<(), String> {
    for b in BUILT_IN {
        let b = Prefix::parse(b).expect("built-in prefix");
        if b.overlaps(p) {
            return Err(format!("{} is or holds a private, loopback, link-local, multicast, broadcast or reserved address ({}); a LAN device is quarantined, never blocked", p.render(), b.render()));
        }
    }
    Ok(())
}

/// The never-block set from the facts (S-03, S-09): the reason, when the target is or holds one of them.
pub fn check_facts(p: &Prefix, f: &Facts) -> Result<(), String> {
    let groups: [(&[IpAddr], &str); 6] = [
        (&f.router, "one of the router's own addresses"),
        (&f.gateways, "a default gateway of the router"),
        (&f.dns, "a DNS server of the router"),
        (&f.local, "an address of this PC"),
        (&f.resolvers, "a DNS resolver of this PC"),
        (&f.configured, "the router or the honeypot set in Settings -> Network"),
    ];
    for (ips, what) in groups {
        if let Some(ip) = ips.iter().find(|ip| p.contains(**ip)) {
            return Err(format!("{} is or holds {ip}, {what}: it is never blocked", p.render()));
        }
    }
    if let Some(o) = f.owner.iter().find(|o| o.overlaps(p)) {
        return Err(format!("{} is on (or overlaps {}) the owner's never-block list", p.render(), o.render()));
    }
    Ok(())
}

/// The address part of `192.0.2.1/24`, `198.51.100.1%ether1` or ` 203.0.113.53`; `None` for an interface name.
fn ip_part(s: &str) -> Option<IpAddr> {
    let s = s.trim();
    let s = s.split(['/', '%']).next().unwrap_or("");
    s.parse().ok().map(plain)
}

fn items(v: &Value) -> Vec<&Value> {
    match v {
        Value::Array(a) => a.iter().collect(),
        Value::Object(_) => vec![v],
        _ => vec![],
    }
}

/// The router's addresses, default gateways and DNS servers from `/ip/address`, `/ip/route` and `/ip/dns`.
pub fn router_facts(addresses: &Value, routes: &Value, dns: &Value) -> (Vec<IpAddr>, Vec<IpAddr>, Vec<IpAddr>) {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let router = items(addresses).into_iter().filter_map(|a| ip_part(&s(a, "address"))).collect();
    let mut gateways = Vec::new();
    for r in items(routes) {
        if matches!(s(r, "dst-address").as_str(), "0.0.0.0/0" | "::/0") {
            for k in ["gateway", "immediate-gw"] {
                gateways.extend(s(r, k).split(',').filter_map(ip_part));
            }
        }
    }
    let mut servers = Vec::new();
    for d in items(dns) {
        for k in ["servers", "dynamic-servers"] {
            servers.extend(s(d, k).split(',').filter_map(ip_part));
        }
    }
    (router, gateways, servers)
}

/// This PC's IPv4 addresses from `/proc/net/fib_trie`: the `|-- <ip>` line before a `/32 host LOCAL` line.
pub fn parse_fib_trie(text: &str) -> Vec<IpAddr> {
    let mut out = Vec::new();
    let mut last: Option<IpAddr> = None;
    for line in text.lines() {
        let t = line.trim();
        if let Some(ip) = t.strip_prefix("|-- ") {
            last = ip.trim().parse().ok();
        } else if t.contains("host LOCAL") {
            if let Some(ip) = last {
                if !out.contains(&ip) {
                    out.push(ip);
                }
            }
        }
    }
    out
}

/// This PC's IPv6 addresses from `/proc/net/if_inet6` (32 hex digits first on each line).
pub fn parse_if_inet6(text: &str) -> Vec<IpAddr> {
    text.lines().filter_map(|l| l.split_whitespace().next()).filter_map(|h| u128::from_str_radix(h, 16).ok().filter(|_| h.len() == 32)).map(|n| IpAddr::V6(Ipv6Addr::from(n))).collect()
}

/// The `nameserver` lines of a resolv.conf.
pub fn parse_resolv(text: &str) -> Vec<IpAddr> {
    text.lines().filter_map(|l| l.trim().strip_prefix("nameserver")).filter_map(ip_part).collect()
}

/// This PC's addresses and resolvers, read from files (no program is started).
pub fn read_local() -> (Vec<IpAddr>, Vec<IpAddr>) {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let mut local = parse_fib_trie(&read("/proc/net/fib_trie"));
    local.extend(parse_if_inet6(&read("/proc/net/if_inet6")));
    let mut resolvers = parse_resolv(&read("/etc/resolv.conf"));
    resolvers.extend(parse_resolv(&read("/run/systemd/resolve/resolv.conf")));
    (local, resolvers)
}

/// The host part of `mikrotik.host` (`192.0.2.1`, `192.0.2.1:8443`, `[2001:db8::1]:443`) when it is an address.
pub fn host_ip(host: &str) -> Option<IpAddr> {
    let h = host.trim();
    if let Some(rest) = h.strip_prefix('[') {
        return rest.split(']').next().and_then(|a| a.parse().ok());
    }
    h.parse().ok().or_else(|| h.rsplit_once(':').and_then(|(a, _)| a.parse().ok())).map(plain)
}

#[cfg(test)]
mod tests;
