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
        if addr.is_ipv6() && !mapped {
            return Err(format!("'{s}' is an IPv6 address: the router's /ip firewall address-list holds IPv4 only, and blocking IPv6 (/ipv6) comes with a later stage"));
        }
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

/// Private, shared, loopback, link-local, protocol-assignment, benchmarking, multicast, broadcast and reserved ranges (S-03, O5, O6).
/// A LAN device is quarantined, never put on `kagent-block`, whose raw drop would cut it off entirely. IPv6 targets are refused by
/// `Prefix::parse`. The documentation ranges (192.0.2.0/24, 198.51.100.0/24, 203.0.113.0/24) stay blockable: the tests use them as
/// public addresses, and no real host has them.
const BUILT_IN: &[&str] = &[
    "0.0.0.0/8", "10.0.0.0/8", "100.64.0.0/10", "127.0.0.0/8", "169.254.0.0/16", "172.16.0.0/12", "192.0.0.0/24", "192.168.0.0/16", "198.18.0.0/15",
    "224.0.0.0/4", "240.0.0.0/4",
];

/// What the never-block check knows (network-guard.md section 4.2).
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub router: Vec<IpAddr>,
    pub gateways: Vec<IpAddr>,
    /// The far end of a point-to-point link of the router (the `network` of a /32 address: the PPPoE peer).
    pub peers: Vec<IpAddr>,
    pub dns: Vec<IpAddr>,
    /// The router's DNS over HTTPS server (`use-doh-server`), as an address or resolved from the router's DNS cache.
    pub doh: Vec<IpAddr>,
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
    let groups: [(&[IpAddr], &str); 8] = [
        (&f.router, "one of the router's own addresses"),
        (&f.gateways, "a default gateway of the router"),
        (&f.peers, "the far end of a point-to-point link of the router (PPPoE)"),
        (&f.dns, "a DNS server of the router"),
        (&f.doh, "the router's DNS over HTTPS server"),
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

/// What the router says about itself (section 4.2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RouterFacts {
    pub router: Vec<IpAddr>,
    pub gateways: Vec<IpAddr>,
    pub peers: Vec<IpAddr>,
    pub dns: Vec<IpAddr>,
    pub doh: Vec<IpAddr>,
    /// The DoH server's host name when it is not an address: resolved from the router's DNS cache by the caller.
    pub doh_host: Option<String>,
}

/// The host of `https://<host>[:port]/dns-query`.
fn url_host(url: &str) -> Option<String> {
    let rest = url.trim().strip_prefix("https://").or_else(|| url.trim().strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit_once('@').map(|(_, h)| h).unwrap_or(host);
    let host = if let Some(v6) = host.strip_prefix('[') { v6.split(']').next()? } else { host.split(':').next()? };
    (!host.is_empty()).then(|| host.to_string())
}

/// The router's addresses, peers, default gateways, DNS servers and DoH server from `/ip/address`, `/ip/route` and `/ip/dns`. Fails
/// closed: an answer that is not the expected shape (not a list, an empty list of addresses, nothing parsed) is an error, never empty facts.
pub fn router_facts(addresses: &Value, routes: &Value, dns: &Value) -> Result<RouterFacts, String> {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let Some(addrs) = addresses.as_array() else { return Err("the router's /ip/address answer is not a list".into()) };
    let Some(routes) = routes.as_array() else { return Err("the router's /ip/route answer is not a list".into()) };
    let dns = match dns {
        Value::Object(_) => dns,
        Value::Array(a) if a.len() == 1 && a[0].is_object() => &a[0],
        _ => return Err("the router's /ip/dns answer is not one record".into()),
    };
    let mut f = RouterFacts::default();
    for a in addrs {
        let address = s(a, "address");
        if let Some(ip) = ip_part(&address) {
            f.router.push(ip);
            if address.ends_with("/32") {
                f.peers.extend(ip_part(&s(a, "network")).filter(|n| *n != ip));
            }
        }
    }
    if f.router.is_empty() {
        return Err("the router's /ip/address answer holds no address".into());
    }
    for r in routes {
        if matches!(s(r, "dst-address").as_str(), "0.0.0.0/0" | "::/0") {
            for k in ["gateway", "immediate-gw"] {
                f.gateways.extend(s(r, k).split(',').filter_map(ip_part));
            }
        }
    }
    for k in ["servers", "dynamic-servers"] {
        f.dns.extend(s(dns, k).split(',').filter_map(ip_part));
    }
    if let Some(host) = url_host(&s(dns, "use-doh-server")) {
        match host.parse::<IpAddr>() {
            Ok(ip) => f.doh.push(plain(ip)),
            Err(_) => f.doh_host = Some(host),
        }
    }
    Ok(f)
}

/// The A records of a name in the router's DNS cache (`/ip/dns/cache`: `name`, `type`, `data`).
pub fn cache_addresses(cache: &Value) -> Vec<IpAddr> {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    cache.as_array().into_iter().flatten().filter(|e| matches!(s(e, "type").as_str(), "A" | "")).filter_map(|e| ip_part(&s(e, "data")).or_else(|| ip_part(&s(e, "address")))).collect()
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

/// This PC's addresses and resolvers, read from files (no program is started). A failed read of `/proc/net/fib_trie`, or one with
/// no address in it, is an error: the check would otherwise run without this PC. `if_inet6` is absent with IPv6 off; resolv.conf may
/// be absent.
pub fn read_local() -> Result<(Vec<IpAddr>, Vec<IpAddr>), String> {
    let trie = std::fs::read_to_string("/proc/net/fib_trie").map_err(|e| format!("could not read this PC's addresses (/proc/net/fib_trie: {e})"))?;
    let mut local = parse_fib_trie(&trie);
    if local.is_empty() {
        return Err("no address of this PC in /proc/net/fib_trie".into());
    }
    match std::fs::read_to_string("/proc/net/if_inet6") {
        Ok(t) => local.extend(parse_if_inet6(&t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("could not read this PC's IPv6 addresses (/proc/net/if_inet6: {e})")),
    }
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let mut resolvers = parse_resolv(&read("/etc/resolv.conf"));
    resolvers.extend(parse_resolv(&read("/run/systemd/resolve/resolv.conf")));
    Ok((local, resolvers))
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
