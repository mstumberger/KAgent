//! A sign as an alert (security-checks.md section 19.1 G6 and G7; security work): fixed sentences with the server's label, addresses,
//! counts, times, status numbers, class names and ATT&CK ids. Nothing is proposed, so nothing is changed by one.

use std::net::IpAddr;
use std::time::Duration;

use super::settings::Target;
use super::signs_judge::Sign;
use super::signs_rules::*;
use super::signs_window::{ALERTS_MAX, COOLDOWN_SECS, DECOYS_MAX};
use crate::watch::{Hit, Severity};

pub const INSIDE: &str = "The source is an address inside your network.";
/// Said instead of a source for a decoy of a server behind a proxy.
pub const SOURCE_UNKNOWN: &str = "The server is behind a proxy, so the source is not known.";

/// Under the line that refuses an address.
pub const REFUSE_WARNING: &str = "Not if this is your own address, a proxy or a shared network: a link on another page can make anyone's browser ask for the path.";

/// Private, loopback, link-local, carrier-grade NAT and unique-local addresses: judged like any other, and said.
pub fn inside(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(a) => a.is_private() || a.is_loopback() || a.is_link_local() || (a.octets()[0] == 100 && a.octets()[1] & 0xc0 == 64),
        IpAddr::V6(a) => a.is_loopback() || (a.segments()[0] & 0xfe00) == 0xfc00 || (a.segments()[0] & 0xffc0) == 0xfe80,
    }
}

fn moment(at: u64) -> String {
    i64::try_from(at).ok().and_then(|at| chrono::DateTime::from_timestamp(at, 0)).unwrap_or_default().format("%Y-%m-%d %H:%M:%S UTC").to_string()
}

/// The source as it is told: an IPv6 one is its /64.
fn shown(address: IpAddr) -> String {
    match address {
        IpAddr::V6(a) if !a.is_loopback() => format!("{a}/64"),
        other => other.to_string(),
    }
}

fn title(sign: &Sign, label: &str) -> String {
    let (n, other) = (sign.count, sign.other);
    if sign.rule == DECOY {
        return match sign.source.map(shown) {
            Some(source) => format!("{label}: {source} asked for a decoy path"),
            None => format!("{label}: a decoy path was asked for"),
        };
    }
    let Some(source) = sign.source.map(shown) else { return format!("{label}: one account failed to log in from {n} addresses") };
    match sign.rule {
        PROBE_BURST => format!("{label}: {source} asked for {n} missing or sensitive paths in 5 min"),
        LOGIN_SPRAY => format!("{label}: {source} failed to log in as {n} different accounts"),
        LOGIN_AFTER => format!("{label}: {source} logged in after {n} failed logins"),
        OBJECT_WALK => format!("{label}: {source} walked {n} numbered paths, {other} requests refused or missing"),
        MULTI_STAGE => format!("{label}: {source} showed {n} of 4 stages of an attack"),
        _ => format!("{label}: {source} made {n} more requests after {other} refusals"),
    }
}

fn evidence(sign: &Sign) -> String {
    let list = |v: Vec<String>| v.join(", ");
    let mut lines = vec![format!("from {} to {}", moment(sign.from), moment(sign.to)), format!("count: {}", sign.count)];
    if let Some(source) = sign.source {
        lines.push(format!("source: {}", shown(source)));
        // No line that would refuse the inside of the owner's own network.
        if sign.rule == DECOY && !inside(source) {
            // The address as the standard library prints the parsed one, never text of the log. An IPv6 source is a whole /64.
            let what = if source.is_ipv6() { "network" } else { "address" };
            lines.push(format!("to refuse this {what} in nginx: `deny {};`", shown(source)));
            lines.push(REFUSE_WARNING.to_string());
        }
    } else if sign.rule == DECOY {
        lines.push(SOURCE_UNKNOWN.to_string());
    }
    if !sign.sources.is_empty() {
        lines.push(format!("sources: {}", list(sign.sources.iter().map(|a| shown(*a)).collect())));
    }
    if !sign.statuses.is_empty() {
        lines.push(format!("status numbers: {}", list(sign.statuses.iter().map(|s| s.to_string()).collect())));
        lines.push(format!("path classes: {}", list(sign.classes.iter().map(|c| c.to_string()).collect())));
        lines.push(format!("bytes answered: {}", sign.bytes));
    }
    let names = rule_of(sign.rule).attack.iter().filter_map(|id| ATTACK.iter().find(|a| a.0 == *id).map(|a| format!("{} {}", a.0, a.1))).collect();
    lines.push(format!("ATT&CK (our mapping): {}", list(names)));
    lines.join("\n")
}

pub fn hit(sign: &Sign, target: &Target) -> Hit {
    let rule = rule_of(sign.rule);
    let spread = || if sign.rule == DECOY { "proxy".to_string() } else { format!("spread-{}", sign.ordinal) };
    let source = sign.source.map_or_else(spread, shown);
    let all_inside = match sign.source {
        Some(a) => inside(a),
        None => !sign.sources.is_empty() && sign.sources.iter().all(|a| inside(*a)),
    };
    let cause = if all_inside { format!("{} {INSIDE}", rule.says) } else { rule.says.to_string() };
    Hit {
        rule: rule.id,
        key: format!("signs:{}:{}:{source}", rule.id, target.id),
        severity: sign.severity(),
        title: title(sign, &target.label),
        cause,
        evidence: evidence(sign),
        proposal: String::new(),
        threshold: None,
        cooldown: Duration::from_secs(COOLDOWN_SECS.unsigned_abs()),
    }
}

/// The addresses that asked for a decoy past `DECOYS_MAX` of one pass, counted: a decoy alert all the same.
pub fn more_decoys(further: usize, target: &Target) -> Hit {
    let rule = rule_of(DECOY);
    Hit {
        rule: rule.id,
        key: format!("signs:{}:{}:more", rule.id, target.id),
        severity: rule.severity,
        title: format!("{}: decoy paths were asked for from {further} further addresses", target.label),
        cause: rule.says.to_string(),
        evidence: format!("At most {DECOYS_MAX} addresses an hour are told one by one."),
        proposal: String::new(),
        threshold: None,
        cooldown: Duration::from_secs(COOLDOWN_SECS.unsigned_abs()),
    }
}

pub const MORE_RULE: &str = "srv-signs-more";
pub const MORE_SAYS: &str = "More addresses did the same kind of thing than are told one by one.";

/// The sources of one pass past the cap, counted.
pub fn more(further: usize, target: &Target) -> Hit {
    Hit {
        rule: MORE_RULE,
        key: format!("signs-more:{}", target.id),
        severity: Severity::Review,
        title: format!("{}: attack signs from {further} further sources", target.label),
        cause: MORE_SAYS.to_string(),
        evidence: format!("The {ALERTS_MAX} highest of this pass are told one by one."),
        proposal: String::new(),
        threshold: None,
        cooldown: Duration::from_secs(COOLDOWN_SECS.unsigned_abs()),
    }
}
