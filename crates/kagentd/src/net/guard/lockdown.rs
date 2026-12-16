//! The lockdown (docs/specs/network-guard.md section 22): the owner's emergency cut. One dynamic entry `0.0.0.0/0` in `kagent-lockdown`
//! with a timeout of 5 to 60 minutes, matched by the owner's forward rule `kagent:lockdown`. The router ends it by itself; KAgent never
//! keeps a timer that cuts or restores anything. Only the owner's route calls `start`: no tool, agent token, worker or voice path exists.

use serde_json::{json, Value};

use super::actions::{self, Done, Who, LOCKDOWN};
use super::clean;
use super::limits::{self, parse_duration};
use super::registry::BlockRow;
use super::targets::Prefix;
use super::{contain, Plan, LOCKDOWN_LIST};
use crate::net::allow::LOCKDOWN_ADDRESS;
use crate::net::Net;

pub const MIN_MINUTES: i64 = 5;
pub const MAX_MINUTES: i64 = 60;
pub const DEFAULT_MINUTES: i64 = 10;

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// The minutes the owner asked for: absent is 10; anything outside 5 to 60 is refused, never replaced.
pub fn minutes(m: Option<i64>) -> Result<i64, String> {
    match m {
        None => Ok(DEFAULT_MINUTES),
        Some(m) if (MIN_MINUTES..=MAX_MINUTES).contains(&m) => Ok(m),
        Some(m) => Err(format!("a lockdown lasts {MIN_MINUTES} to {MAX_MINUTES} minutes, not {m}; nothing was sent")),
    }
}

/// The remaining time of a dynamic entry as the router writes it: a RouterOS duration (`9m48s`, with `ms` at the end on some
/// versions) or `hh:mm:ss`, maybe after a `1d`. Which one the REST API sends is not verified (section 22.4): both are read. The text is
/// the router's and is never trusted further than a number.
pub fn left_secs(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.is_empty() || s.len() > 32 || !s.is_ascii() {
        return None;
    }
    if s.contains(':') {
        let (days, hms) = match s.rfind(|c: char| c.is_ascii_alphabetic()) {
            Some(i) => (parse_duration(&s[..=i]).ok()?, &s[i + 1..]),
            None => (0, s),
        };
        let parts: Vec<u64> = hms.split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
        let [h, m, sec] = parts[..] else { return None };
        return h.checked_mul(3600)?.checked_add(m.checked_mul(60)?)?.checked_add(sec)?.checked_add(days);
    }
    let s = match s.strip_suffix("ms") {
        Some(rest) => rest.trim_end_matches(|c: char| c.is_ascii_digit()),
        None => s,
    };
    if s.is_empty() {
        return Some(0);
    }
    parse_duration(s).ok()
}

/// Every check of section 22.2 that runs before the write. `Err` is the reason, and nothing was sent but the reads.
pub async fn plan(net: &Net, m: Option<i64>, now: i64) -> Result<Plan, String> {
    let cfg = net.guard.config();
    limits::kill_switch(&cfg)?;
    net.router.writes_allowed()?;
    let m = minutes(m)?;
    let Some(registry) = &net.guard.registry else {
        return Err("the guard's registry (net.sqlite) cannot be opened, so the caps cannot be checked; nothing was sent to the router".into());
    };
    limits::check_caps(&registry.counts(now), &cfg)?;
    let rules = contain::read(&net.router).await.map_err(|e| format!("could not read the router's firewall rules ({e:#}): the router does not answer, so a lockdown cannot be made or checked; nothing was sent"))?;
    if !rules.lockdown {
        return Err("the router has no enabled rule 'kagent:lockdown' in /ip/firewall/filter, so a lockdown would cut nothing. Paste the lockdown line of the setup (kagentd mikrotik-setup) on the router first; nothing was sent".into());
    }
    if let Some(e) = router_entry(net).await.map_err(|e| format!("could not read the lockdown list ({e}); nothing was sent"))? {
        let left = clean::line(e.get("timeout").and_then(Value::as_str).unwrap_or("unknown"), clean::OTHER);
        return Err(format!("a lockdown is already on ({left} left); End now first to start a new one"));
    }
    let secs = (m * 60) as u64;
    Ok(Plan { target: Prefix::parse(LOCKDOWN_ADDRESS)?, secs, timeout: limits::render(secs), comment: limits::comment("lockdown by the owner") })
}

/// Start a lockdown: the owner's click only. One at a time with every block (`block_lock`), so the caps and "already on" cannot race.
pub async fn start(net: &Net, m: Option<i64>, who: &Who) -> Result<Done, String> {
    let _one = net.guard.block_lock.lock().await;
    let now = now();
    let plan = plan(net, m, now).await?;
    limits::kill_switch(&net.guard.config())?;
    let req = super::BlockRequest { address: LOCKDOWN_ADDRESS.into(), minutes: Some(m.unwrap_or(DEFAULT_MINUTES)), timeout: None, reason: String::new(), alert_id: None };
    Ok(actions::commit(net, &plan, &req, &LOCKDOWN, who, now).await)
}

/// The registry's lockdown that has not ended, newest first.
fn row(net: &Net) -> Option<BlockRow> {
    let mut rows: Vec<BlockRow> = net.guard.registry.as_ref()?.unended().into_iter().filter(|r| r.list == LOCKDOWN_LIST && !r.router_id.is_empty()).collect();
    rows.sort_by_key(|r| -r.created);
    rows.into_iter().next()
}

/// The router's lockdown entry, if any. `Err` when the list cannot be read.
async fn router_entry(net: &Net) -> Result<Option<Value>, String> {
    let list = net.router.get_where("/ip/firewall/address-list", &[("list", LOCKDOWN_LIST)]).await.map_err(|e| format!("{e:#}"))?;
    Ok(list.as_array().into_iter().flatten().find(|e| e.get("list").and_then(Value::as_str) == Some(LOCKDOWN_LIST)).cloned())
}

/// End now: deletes exactly the registry's lockdown entry and nothing else. The kill switch does not stop it.
pub async fn end(net: &Net, who: &Who) -> Result<Done, String> {
    let row = row(net).ok_or("no lockdown made by KAgent is on (an entry made by someone else is removed on the router)")?;
    actions::remove(net, &LOCKDOWN, LOCKDOWN_ADDRESS, false, Some((&row.router_id, &row.id)), who).await
}

/// `GET /api/netguard/lockdown`: the remaining time is the router's, so a restart of KAgent goes on counting from it (section 22.4).
pub async fn status(net: &Net) -> Value {
    let now = now();
    let cfg = net.guard.config();
    let mine = row(net);
    let limits = json!({"min": MIN_MINUTES, "max": MAX_MINUTES, "default": DEFAULT_MINUTES});
    match router_entry(net).await {
        Ok(entry) => {
            let rule = contain::read(&net.router).await.ok().map(|c| c.lockdown);
            let Some(e) = entry else {
                return json!({"active": false, "secondsLeft": null, "until": null, "blockId": null, "madeByKAgent": null, "rule": rule, "routerOk": true, "blockingEnabled": cfg.enabled, "minutes": limits});
            };
            let id = e.get(".id").and_then(Value::as_str).unwrap_or("");
            let known = mine.as_ref().filter(|r| r.router_id == id);
            let left = e.get("timeout").and_then(Value::as_str).and_then(left_secs);
            json!({
                "active": true,
                "secondsLeft": left,
                "until": left.map(|l| now + l as i64),
                "blockId": known.map(|r| r.id.clone()),
                "madeByKAgent": known.is_some(),
                "rule": rule,
                "routerOk": true,
                "blockingEnabled": cfg.enabled,
                "minutes": limits,
            })
        }
        Err(_) => {
            let on = mine.as_ref().filter(|r| r.expires > now);
            json!({"active": on.is_some(), "secondsLeft": null, "until": on.map(|r| r.expires), "blockId": on.map(|r| r.id.clone()), "madeByKAgent": on.map(|_| true), "rule": null, "routerOk": false, "blockingEnabled": cfg.enabled, "minutes": limits})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_minutes_and_the_routers_remaining_time() {
        assert_eq!(minutes(None), Ok(10));
        assert_eq!(minutes(Some(5)), Ok(5));
        assert_eq!(minutes(Some(60)), Ok(60));
        for bad in [0, 4, 61, -10, i64::MAX] {
            assert!(minutes(Some(bad)).is_err(), "{bad}");
        }
        // From documentation, not recorded: RouterOS durations, and the clock form some versions print.
        assert_eq!(left_secs("9m48s"), Some(588));
        assert_eq!(left_secs("9m48s500ms"), Some(588));
        assert_eq!(left_secs("1h"), Some(3600));
        assert_eq!(left_secs("00:09:48"), Some(588));
        assert_eq!(left_secs("1d00:00:10"), Some(86_410));
        assert_eq!(left_secs("750ms"), Some(0));
        for bad in ["", "soon", "9m48", "1:2", "18446744073709551615:0:0", "\u{202e}9m", "99999999999999999999999999999999999w", "1:2:3:4"] {
            assert_eq!(left_secs(bad), None, "{bad}");
        }
    }
}
