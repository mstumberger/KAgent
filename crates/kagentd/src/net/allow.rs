//! The write allowlist of the router client (docs/specs/network-guard.md S-16, sections 6.1, 22.2 and 23.2). RouterOS cannot limit a
//! `write` user to one menu, so KAgent limits itself: `Router::write` calls `allowed_write` before any request, and anything not listed
//! here never reaches the router. Exact paths and exact fields only.

use std::net::{IpAddr, Ipv4Addr};

use serde_json::Value;

use super::guard::limits::parse_duration;

/// The address lists KAgent may write (S-16, O13).
pub const KAGENT_LISTS: [&str; 3] = ["kagent-block", "kagent-quarantine", "kagent-lockdown"];
/// The lockdown's one entry (section 22.1): every source address. It exists in `kagent-lockdown` only (S-04).
pub const LOCKDOWN_ADDRESS: &str = "0.0.0.0/0";
/// The lockdown's IPv6 entry (section 22.1): every IPv6 source, in the IPv6 list `kagent-lockdown` only.
pub const LOCKDOWN_ADDRESS6: &str = "::/0";
/// The two menus of address lists: IPv4 and IPv6.
pub const V4_LISTS: &str = "/ip/firewall/address-list";
pub const V6_LISTS: &str = "/ipv6/firewall/address-list";
/// A lockdown lasts 5 to 60 minutes (section 22.2).
pub const LOCKDOWN_SECS: std::ops::RangeInclusive<u64> = 300..=3600;

/// A router `.id` as the router gives it: `*` and hex digits.
pub fn valid_id(id: &str) -> bool {
    id.len() >= 2 && id.len() <= 17 && id.starts_with('*') && id[1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn address_entry(body: &Value) -> Result<(), String> {
    let Some(obj) = body.as_object() else { return Err("an address-list entry is a JSON object".into()) };
    if let Some(k) = obj.keys().find(|k| !["list", "address", "timeout", "comment"].contains(&k.as_str())) {
        return Err(format!("the field '{k}' is not written to the router"));
    }
    let text = |k: &str| obj.get(k).and_then(Value::as_str).unwrap_or("");
    let list = text("list");
    if !KAGENT_LISTS.contains(&list) {
        return Err(format!("only KAgent's lists are written, not '{list}'"));
    }
    let timeout = text("timeout");
    if timeout.is_empty() {
        return Err("an entry without a timeout would be permanent".into());
    }
    if text("address") == LOCKDOWN_ADDRESS6 {
        return Err(format!("{LOCKDOWN_ADDRESS6} is the IPv6 half of the lockdown and goes to {V6_LISTS} only"));
    }
    let lockdown = list == "kagent-lockdown";
    if lockdown != (text("address") == LOCKDOWN_ADDRESS) {
        return Err(if lockdown { format!("kagent-lockdown holds only its one entry {LOCKDOWN_ADDRESS}") } else { format!("{LOCKDOWN_ADDRESS} is only the lockdown's entry, never a block") });
    }
    if lockdown && !parse_duration(timeout).is_ok_and(|s| LOCKDOWN_SECS.contains(&s)) {
        return Err("a lockdown lasts 5 to 60 minutes".into());
    }
    Ok(())
}

/// The IPv6 half of a lockdown (section 22.2): in `/ipv6/firewall/address-list` only the list `kagent-lockdown`, only the address `::/0`,
/// a timeout from 5 minutes to 1 hour, and a comment. Nothing else is ever written to the IPv6 menu.
fn lockdown_entry6(body: &Value) -> Result<(), String> {
    let Some(obj) = body.as_object() else { return Err("an address-list entry is a JSON object".into()) };
    if let Some(k) = obj.keys().find(|k| !["list", "address", "timeout", "comment"].contains(&k.as_str())) {
        return Err(format!("the field '{k}' is not written to the router"));
    }
    let text = |k: &str| obj.get(k).and_then(Value::as_str).unwrap_or("");
    if text("list") != "kagent-lockdown" || text("address") != LOCKDOWN_ADDRESS6 {
        return Err(format!("{V6_LISTS} takes only the lockdown's one entry {LOCKDOWN_ADDRESS6} in kagent-lockdown"));
    }
    if !parse_duration(text("timeout")).is_ok_and(|s| LOCKDOWN_SECS.contains(&s)) {
        return Err("a lockdown lasts 5 to 60 minutes".into());
    }
    Ok(())
}

/// An IPv4 address of the LAN (or this PC's loopback, where the tests' fake router lives), as text the router takes.
fn lan_v4(s: &str) -> bool {
    s.parse::<Ipv4Addr>().is_ok_and(|a| a.to_string() == s && (super::flows::is_lan(&IpAddr::V4(a)) || a.is_loopback()))
}

/// The five sniffer fields a session sets and writes back at its end.
pub const SNIFF_FIELDS: [&str; 5] = ["filter-ip-address", "filter-port", "streaming-enabled", "streaming-server", "filter-stream"];

/// One field of the owner's own sniffer settings, written back at the end of a session (section 23.4): a switch `yes` or `no`, a filter
/// of at most 16 addresses or prefixes, ports by number, range or name, and a stream server of the LAN (or none). Nothing wider: a
/// stream to an address outside the LAN is never written.
pub fn restore_field(k: &str, v: &str) -> bool {
    fn list(v: &str, item: impl Fn(&str) -> bool) -> bool {
        v.is_empty() || (v.split(',').count() <= 16 && v.split(',').all(item))
    }
    match k {
        "streaming-enabled" | "filter-stream" => v == "yes" || v == "no",
        "streaming-server" => {
            let ip = match v.rsplit_once(':') {
                Some((ip, port)) if !port.is_empty() && port.len() <= 5 && port.chars().all(|c| c.is_ascii_digit()) => ip,
                _ => v,
            };
            v.is_empty() || ip == "0.0.0.0" || lan_v4(ip)
        }
        "filter-ip-address" => list(v, |x| {
            let (a, len) = x.split_once('/').map_or((x, None), |(a, l)| (a, Some(l)));
            a.parse::<IpAddr>().is_ok_and(|ip| len.is_none_or(|l| l.parse::<u8>().is_ok_and(|n| n <= if ip.is_ipv4() { 32 } else { 128 })))
        }),
        "filter-port" => list(v, |x| !x.is_empty() && x.len() <= 20 && x.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')),
        _ => false,
    }
}

/// `POST /tool/sniffer/set` (section 23.2): either exactly the five fields of a session, or the owner's own settings written back at its
/// end (some of the same five fields, each as `restore_field` allows).
fn sniffer_set(body: &Value) -> Result<(), String> {
    let Some(obj) = body.as_object() else { return Err("the sniffer's settings are a JSON object".into()) };
    let text = |k: &str| obj.get(k).and_then(Value::as_str).unwrap_or("");
    let session = obj.len() == SNIFF_FIELDS.len()
        && obj.keys().all(|k| SNIFF_FIELDS.contains(&k.as_str()))
        && text("filter-ip-address").strip_suffix("/32").is_some_and(|d| lan_v4(d) && !d.starts_with("127."))
        && text("filter-port") == "53"
        && text("streaming-enabled") == "yes"
        && text("filter-stream") == "yes"
        && lan_v4(text("streaming-server"));
    let restore = !obj.is_empty() && obj.iter().all(|(k, v)| v.as_str().is_some_and(|s| restore_field(k, s)));
    if session || restore {
        return Ok(());
    }
    Err("the sniffer is set only for one LAN device's DNS port streamed to this PC, or back to the owner's own settings (switches, a filter of at most 16 addresses, ports, a stream server of the LAN)".into())
}

/// The write allowlist (S-16): PUT an entry into a KAgent list (in the IPv6 menu only the lockdown's `::/0`), DELETE an entry by the
/// router's id, and the sniffer's set, start and stop. Nothing else, ever.
pub fn allowed_write(method: &str, path: &str, body: &Value) -> Result<(), String> {
    match method {
        "PUT" if path == V4_LISTS => address_entry(body),
        "PUT" if path == V6_LISTS => lockdown_entry6(body),
        "POST" if path == "/tool/sniffer/set" => sniffer_set(body),
        "POST" if path == "/tool/sniffer/start" || path == "/tool/sniffer/stop" => match body.as_object() {
            Some(o) if o.is_empty() => Ok(()),
            _ => Err(format!("{path} takes no arguments from KAgent")),
        },
        "DELETE" => match path.strip_prefix("/ip/firewall/address-list/").or_else(|| path.strip_prefix("/ipv6/firewall/address-list/")) {
            Some(id) if valid_id(id) => Ok(()),
            _ => Err(format!("DELETE {path} is not allowed")),
        },
        _ => Err(format!("{method} {path} is not allowed: KAgent writes only its own address-list entries")),
    }
}
