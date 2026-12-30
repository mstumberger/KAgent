//! A sign as an alert (security-checks.md section 19.1 G6 and G7; security work): fixed sentences with the server's label, addresses,
//! counts, times, status numbers, class names and ATT&CK ids. Nothing is proposed, so nothing is changed by one.

use std::net::IpAddr;
use std::time::Duration;

use super::settings::Target;
use super::signs_judge::Sign;
use super::signs_rules::*;
use super::signs_window::COOLDOWN_SECS;
use crate::watch::Hit;

pub const INSIDE: &str = "The source is an address inside your network.";

/// Private, loopback and link-local addresses: judged like any other, and said.
pub fn inside(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(a) => a.is_private() || a.is_loopback() || a.is_link_local(),
        IpAddr::V6(a) => a.is_loopback() || (a.segments()[0] & 0xfe00) == 0xfc00 || (a.segments()[0] & 0xffc0) == 0xfe80,
    }
}

fn moment(at: u64) -> String {
    i64::try_from(at).ok().and_then(|at| chrono::DateTime::from_timestamp(at, 0)).unwrap_or_default().format("%Y-%m-%d %H:%M:%S UTC").to_string()
}

fn title(sign: &Sign, label: &str) -> String {
    let (n, other) = (sign.count, sign.other);
    let Some(source) = sign.source else { return format!("{label}: one account failed to log in from {n} addresses") };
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
        lines.push(format!("source: {source}"));
    }
    if !sign.sources.is_empty() {
        lines.push(format!("sources: {}", list(sign.sources.iter().map(|a| a.to_string()).collect())));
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
    let source = sign.source.map_or_else(|| "spread".to_string(), |a| a.to_string());
    let all_inside = match sign.source {
        Some(a) => inside(a),
        None => !sign.sources.is_empty() && sign.sources.iter().all(|a| inside(*a)),
    };
    let cause = if all_inside { format!("{} {INSIDE}", rule.says) } else { rule.says.to_string() };
    Hit {
        rule: rule.id,
        key: format!("signs:{}:{}:{source}", rule.id, target.id),
        severity: rule.severity,
        title: title(sign, &target.label),
        cause,
        evidence: evidence(sign),
        proposal: String::new(),
        threshold: None,
        cooldown: Duration::from_secs(COOLDOWN_SECS.unsigned_abs()),
    }
}
