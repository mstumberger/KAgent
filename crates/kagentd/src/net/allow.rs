//! The write allowlist of the router client (docs/specs/network-guard.md S-16, sections 6.1, 22.2 and 23.2). RouterOS cannot limit a
//! `write` user to one menu, so KAgent limits itself: `Router::write` calls `allowed_write` before any request, and anything not listed
//! here never reaches the router. Exact paths and exact fields only.

use serde_json::Value;

use super::guard::limits::parse_duration;

/// The address lists KAgent may write (S-16, O13).
pub const KAGENT_LISTS: [&str; 3] = ["kagent-block", "kagent-quarantine", "kagent-lockdown"];
/// The lockdown's one entry (section 22.1): every source address. It exists in `kagent-lockdown` only (S-04).
pub const LOCKDOWN_ADDRESS: &str = "0.0.0.0/0";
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
    let lockdown = list == "kagent-lockdown";
    if lockdown != (text("address") == LOCKDOWN_ADDRESS) {
        return Err(if lockdown { format!("kagent-lockdown holds only its one entry {LOCKDOWN_ADDRESS}") } else { format!("{LOCKDOWN_ADDRESS} is only the lockdown's entry, never a block") });
    }
    if lockdown && !parse_duration(timeout).is_ok_and(|s| LOCKDOWN_SECS.contains(&s)) {
        return Err("a lockdown lasts 5 to 60 minutes".into());
    }
    Ok(())
}

/// The write allowlist (S-16): PUT an entry into a KAgent list, DELETE an entry by the router's id. Nothing else, ever.
pub fn allowed_write(method: &str, path: &str, body: &Value) -> Result<(), String> {
    match method {
        "PUT" if path == "/ip/firewall/address-list" => address_entry(body),
        "DELETE" => match path.strip_prefix("/ip/firewall/address-list/") {
            Some(id) if valid_id(id) => Ok(()),
            _ => Err(format!("DELETE {path} is not allowed")),
        },
        _ => Err(format!("{method} {path} is not allowed: KAgent writes only its own address-list entries")),
    }
}
