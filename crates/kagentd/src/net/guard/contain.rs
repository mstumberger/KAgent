//! "Containment ready" (docs/specs/network-guard.md sections 10 and 12): the owner pasted the drop rules of the setup lines
//! (section 18) and they are enabled. Read from `/ip/firewall/raw` and `/ip/firewall/filter`; comments are the router's text and
//! are cleaned. KAgent never writes either menu. Whether the router user can write is not probed: a probe would be a write.

use serde_json::Value;

use super::clean;
use crate::net::mikrotik::Router;
use crate::watch::{Hit, Severity};

/// Which of the owner-pasted rules are there and enabled.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Containment {
    pub block: bool,
    pub quarantine: bool,
    pub lockdown: bool,
    /// The same rule in `/ipv6/firewall/filter`: without it the lockdown cuts IPv4 only (section 22.1).
    pub lockdown6: bool,
}

/// The rule's comment: `kagent:block-in`, `kagent:quarantine`, `kagent:lockdown`; the older setup line wrote just `kagent` for the
/// block rule, which still counts for the block.
fn comment(e: &Value) -> String {
    clean::line(e.get("comment").and_then(Value::as_str).unwrap_or(""), clean::OTHER)
}

/// The router writes booleans as the strings `true` and `false`.
fn enabled(e: &Value) -> bool {
    !matches!(e.get("disabled"), Some(Value::String(s)) if s == "true") && e.get("disabled") != Some(&Value::Bool(true))
}

pub fn parse(raw: &Value, filter: &Value) -> Containment {
    let mut c = Containment::default();
    for e in raw.as_array().into_iter().flatten().filter(|e| enabled(e)) {
        let k = comment(e);
        c.block |= k == "kagent" || k.starts_with("kagent:block");
        c.quarantine |= k.starts_with("kagent:quarantine");
    }
    for e in filter.as_array().into_iter().flatten().filter(|e| enabled(e)) {
        c.lockdown |= comment(e).starts_with("kagent:lockdown");
    }
    c
}

/// The lockdown's rule in `/ipv6/firewall/filter`.
pub fn parse6(filter6: &Value) -> bool {
    filter6.as_array().into_iter().flatten().filter(|e| enabled(e)).any(|e| comment(e).starts_with("kagent:lockdown"))
}

/// Three reads. `Err` when the router cannot be read (not "missing"). The IPv6 menu that cannot be read (IPv6 switched off on the
/// router) counts as no IPv6 rule.
pub async fn read(router: &Router) -> anyhow::Result<Containment> {
    let props = [(".proplist", "comment,disabled,chain,action")];
    let raw = router.get_where("/ip/firewall/raw", &props).await?;
    let filter = router.get_where("/ip/firewall/filter", &props).await?;
    let mut c = parse(&raw, &filter);
    c.lockdown6 = router.get_where("/ipv6/firewall/filter", &props).await.is_ok_and(|f| parse6(&f));
    Ok(c)
}

/// `guard-containment-missing`: blocking is on but no enabled drop rule for `kagent-block`.
pub fn missing_hit(c: &Containment) -> Option<Hit> {
    if c.block {
        return None;
    }
    Some(Hit {
        rule: "guard-containment-missing",
        key: "cont-missing".into(),
        severity: Severity::High,
        title: "Blocking is switched on, but the router has no drop rule for KAgent's block list".into(),
        cause: "no enabled rule in /ip/firewall/raw with a comment starting 'kagent:block' (or the older 'kagent') was found, so a block would not cut anything".into(),
        evidence: "checked /ip/firewall/raw and /ip/firewall/filter".into(),
        proposal: "paste the blocking lines of the setup (kagentd mikrotik-setup) on the router, or switch netguard.blocking.enabled off".into(),
        threshold: None,
        cooldown: std::time::Duration::from_secs(24 * 3600),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// From documentation, not recorded: rows of `/ip/firewall/raw` and `/ip/firewall/filter` with the proplist.
    #[test]
    fn the_owners_rules_are_found_only_when_enabled() {
        let raw = json!([{"comment": "kagent:block-in", "disabled": "false", "chain": "prerouting"}, {"comment": "kagent:quarantine", "disabled": "true"}, {"comment": "someone else's"}]);
        let filter = json!([{"comment": "kagent:lockdown", "disabled": "false"}]);
        assert_eq!(parse(&raw, &filter), Containment { block: true, quarantine: false, lockdown: true, lockdown6: false });
        assert!(parse6(&filter) && !parse6(&json!([{"comment": "kagent:lockdown", "disabled": "true"}])) && !parse6(&json!(null)));
        assert_eq!(parse(&json!([{"comment": "kagent"}]), &json!([])), Containment { block: true, quarantine: false, lockdown: false, lockdown6: false }, "the older setup line");
        assert_eq!(parse(&json!([{"comment": "kagent:block-in", "disabled": "true"}]), &json!([])), Containment::default());
        assert_eq!(parse(&json!({"error": 1}), &json!(null)), Containment::default());
        assert!(missing_hit(&Containment::default()).is_some_and(|h| h.severity == Severity::High && h.key == "cont-missing"));
        assert!(missing_hit(&Containment { block: true, ..Default::default() }).is_none());
    }
}
