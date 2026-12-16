//! The lockdown (docs/specs/network-guard.md section 22): the owner's emergency cut. One dynamic entry `0.0.0.0/0` in `kagent-lockdown`
//! with a timeout of 5 to 60 minutes, matched by the owner's forward rule `kagent:lockdown`, and `::/0` in the IPv6 list of the same name
//! when the owner's IPv6 rule is there. The router ends it by itself; KAgent never
//! keeps a timer that cuts or restores anything. Only the owner's route calls `start`: no tool, agent token, worker or voice path exists.

use std::net::Ipv6Addr;

use serde_json::{json, Value};

use super::actions::{self, Done, Kind, Who, LOCKDOWN, LOCKDOWN6};
use super::clean;
use super::limits::{self, parse_duration};
use super::registry::BlockRow;
use super::targets::Prefix;
use super::{contain, Plan, LOCKDOWN_LIST};
use crate::net::allow::{LOCKDOWN_ADDRESS, LOCKDOWN_ADDRESS6};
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

/// What a start will cut: the IPv4 entry always, the IPv6 entry only when the owner's IPv6 rule is there (section 22.1).
pub struct LockPlan {
    pub plan: Plan,
    pub v6: bool,
}

/// Every check of section 22.2 that runs before the write. `Err` is the reason, and nothing was sent but the reads.
pub async fn plan(net: &Net, m: Option<i64>, now: i64) -> Result<LockPlan, String> {
    let cfg = net.guard.config();
    limits::kill_switch(&cfg)?;
    net.router.writes_allowed()?;
    let m = minutes(m)?;
    let Some(registry) = &net.guard.registry else {
        return Err("the guard's registry (net.sqlite) cannot be opened, so the caps cannot be checked; nothing was sent to the router".into());
    };
    let rules = contain::read(&net.router).await.map_err(|e| format!("could not read the router's firewall rules ({e:#}): the router does not answer, so a lockdown cannot be made or checked; nothing was sent"))?;
    if !rules.lockdown {
        return Err("the router has no enabled rule 'kagent:lockdown' in /ip/firewall/filter, so a lockdown would cut nothing. Paste the lockdown line of the setup (kagentd mikrotik-setup) on the router first; nothing was sent".into());
    }
    for kind in [&LOCKDOWN, &LOCKDOWN6] {
        // An IPv6 menu that cannot be read holds no lockdown as far as KAgent can know; the IPv4 one must answer.
        let entry = match router_entry(net, kind).await {
            Ok(e) => e,
            Err(e) if kind.path == LOCKDOWN.path => return Err(format!("could not read the lockdown list ({e}); nothing was sent")),
            Err(_) => None,
        };
        if let Some(e) = entry {
            let left = clean::line(e.get("timeout").and_then(Value::as_str).unwrap_or("unknown"), clean::OTHER);
            return Err(format!("a lockdown is already on ({left} left); End now first to start a new one"));
        }
    }
    // Both entries count toward the caps, before the first write: a start never stops halfway on a cap.
    limits::check_caps_n(&registry.counts(now), &cfg, 1 + u32::from(rules.lockdown6))?;
    let secs = (m * 60) as u64;
    let plan = Plan { target: Prefix::parse(LOCKDOWN_ADDRESS)?, secs, timeout: limits::render(secs), comment: limits::comment("lockdown by the owner") };
    Ok(LockPlan { plan, v6: rules.lockdown6 })
}

/// The IPv6 half of a plan: `::/0`, the same timeout and comment.
fn half6(p: &Plan) -> Plan {
    Plan { target: Prefix { addr: Ipv6Addr::UNSPECIFIED.into(), len: 0 }, ..p.clone() }
}

/// Start a lockdown: the owner's click only. One at a time with every block (`block_lock`), so the caps and "already on" cannot race.
/// The IPv4 entry first; the IPv6 one only after it is on, so an IPv6 half is never on alone. The answer says exactly which half is on.
pub async fn start(net: &Net, m: Option<i64>, who: &Who) -> Result<Done, String> {
    let _one = net.guard.block_lock.lock().await;
    let now = now();
    let lp = plan(net, m, now).await?;
    limits::kill_switch(&net.guard.config())?;
    let req = super::BlockRequest { address: LOCKDOWN_ADDRESS.into(), minutes: Some(m.unwrap_or(DEFAULT_MINUTES)), timeout: None, reason: String::new(), alert_id: None };
    // Each half's undo record names the other half's row, so one Undo in the Changes list ends both (section 22.5).
    let (id4, id6) = (uuid::Uuid::new_v4().to_string(), uuid::Uuid::new_v4().to_string());
    let pair4 = lp.v6.then_some(id6.as_str());
    let mut d = actions::commit_as(net, &lp.plan, &req, &LOCKDOWN, who, now, (&id4, pair4)).await;
    if !d.ok {
        return Ok(d);
    }
    let mins = lp.plan.secs / 60;
    if !lp.v6 {
        d.text = format!("IPv4 is cut for {mins} minutes. IPv6 traffic is NOT cut: the router has no enabled rule 'kagent:lockdown' in /ipv6/firewall/filter, so a device that reaches the internet over IPv6 keeps it. Paste the IPv6 lockdown line of the setup to cut it too.\n{}", d.text);
        return Ok(d);
    }
    let d6 = actions::commit_as(net, &half6(&lp.plan), &req, &LOCKDOWN6, who, now, (&id6, Some(&id4))).await;
    d.v6 = d6.ok;
    d.text = if d6.ok {
        format!("the house is cut off from the internet, IPv4 and IPv6, for {mins} minutes.\n{}{}", d.text, d6.text)
    } else {
        format!("ONLY IPv4 is cut, for {mins} minutes: the IPv6 entry could not be made, so IPv6 traffic still reaches the internet. End now and try again, or look at the router. If the router applied it after all, KAgent takes it over at its next look at the router and End now removes it.\n{}{}", d.text, d6.text)
    };
    Ok(d)
}

/// The registry's lockdown of one half that has not ended, newest first.
fn row(net: &Net, kind: &Kind) -> Option<BlockRow> {
    let six = kind.path == LOCKDOWN6.path;
    let mut rows: Vec<BlockRow> = net.guard.registry.as_ref()?.unended().into_iter().filter(|r| r.list == LOCKDOWN_LIST && !r.router_id.is_empty() && (r.target == LOCKDOWN_ADDRESS6) == six).collect();
    rows.sort_by_key(|r| -r.created);
    rows.into_iter().next()
}

/// The router's lockdown entry of one half, if any. `Err` when the list cannot be read.
async fn router_entry(net: &Net, kind: &Kind) -> Result<Option<Value>, String> {
    let list = net.router.get_where(kind.path, &[("list", LOCKDOWN_LIST)]).await.map_err(|e| format!("{e:#}"))?;
    let address = if kind.path == LOCKDOWN6.path { LOCKDOWN_ADDRESS6 } else { LOCKDOWN_ADDRESS };
    let mine: Vec<&Value> = list.as_array().into_iter().flatten().filter(|e| e.get("list").and_then(Value::as_str) == Some(LOCKDOWN_LIST)).collect();
    // The lockdown's own address first; another entry of the list (made by hand) only when that one is not there.
    Ok(mine.iter().find(|e| e.get("address").and_then(Value::as_str) == Some(address)).or(mine.first()).map(|e| (*e).clone()))
}

/// End now: deletes exactly the registry's lockdown entries (IPv4 and IPv6) and nothing else. The kill switch does not stop it.
pub async fn end(net: &Net, who: &Who) -> Result<Done, String> {
    let rows: Vec<BlockRow> = [&LOCKDOWN, &LOCKDOWN6].into_iter().filter_map(|k| row(net, k)).collect();
    end_rows(net, rows, who).await
}

/// Remove these lockdown rows' entries, both halves always tried. The answer names a half that is still on.
pub(super) async fn end_rows(net: &Net, rows: Vec<BlockRow>, who: &Who) -> Result<Done, String> {
    if rows.is_empty() {
        return Err("no lockdown made by KAgent is on (an entry made by someone else is removed on the router)".into());
    }
    net.router.writes_allowed()?;
    let mut out = Done::default();
    let (mut texts, mut still) = (Vec::new(), Vec::new());
    for r in rows {
        let Some(kind) = actions::kind_of(&r.list, &r.target) else { continue };
        let half = if kind.path == LOCKDOWN6.path { "IPv6" } else { "IPv4" };
        match actions::remove(net, kind, &r.target, false, Some((&r.router_id, &r.id)), who).await {
            Ok(d) => {
                out.removed += d.removed;
                if !d.ok {
                    still.push(half);
                }
                texts.push(d.text);
            }
            Err(e) => {
                still.push(half);
                texts.push(format!("FAILED: {e}"));
            }
        }
    }
    out.ok = still.is_empty();
    if !out.ok {
        texts.insert(0, format!("the {} lockdown is STILL ON: its entry could not be removed. Press End now again or remove it on the router; the router also ends it by itself when its time is up.", still.join(" and ")));
    }
    out.text = texts.join("\n");
    Ok(out)
}

/// One half of the status: whether its entry is on, whether the owner's rule of that half is there and enabled, whether the half is
/// cut (both), its remaining time and whether KAgent made it. `rule` and `cut` are null when the rules could not be read.
fn half(entry: &Option<Value>, mine: &Option<BlockRow>, rule: Option<bool>, now: i64) -> Value {
    let cut = rule.map(|r| r && entry.is_some());
    let Some(e) = entry else {
        return json!({"active": false, "rule": rule, "cut": cut, "secondsLeft": null, "until": null, "blockId": null, "madeByKAgent": null});
    };
    let id = e.get(".id").and_then(Value::as_str).unwrap_or("");
    let known = mine.as_ref().filter(|r| r.router_id == id);
    let left = e.get("timeout").and_then(Value::as_str).and_then(left_secs);
    json!({"active": true, "rule": rule, "cut": cut, "secondsLeft": left, "until": left.map(|l| now + l as i64), "blockId": known.map(|r| r.id.clone()), "madeByKAgent": known.is_some()})
}

/// What is cut, from both halves: `all`, `ipv4`, `ipv6` or `none`. A half is cut only while its entry is on and its rule is there and
/// enabled. Null when it cannot be known.
fn cut(h4: &Value, h6: &Value) -> Value {
    match (h4["cut"].as_bool(), h6["cut"].as_bool()) {
        (Some(true), Some(true)) => json!("all"),
        (Some(true), Some(false)) => json!("ipv4"),
        (Some(false), Some(true)) => json!("ipv6"),
        (Some(false), Some(false)) => json!("none"),
        _ => Value::Null,
    }
}

/// `GET /api/netguard/lockdown`: the remaining time is the router's, so a restart of KAgent goes on counting from it (section 22.4).
/// Each half on its own (`ipv4`, `ipv6`) and `cut` from both; the top level is the IPv4 half (the IPv6 one when only it is on), kept
/// for the End now button.
pub async fn status(net: &Net) -> Value {
    let now = now();
    let cfg = net.guard.config();
    let (mine, mine6) = (row(net, &LOCKDOWN), row(net, &LOCKDOWN6));
    let limits = json!({"min": MIN_MINUTES, "max": MAX_MINUTES, "default": DEFAULT_MINUTES});
    let (h4, h6, router_ok, rule) = match router_entry(net, &LOCKDOWN).await {
        Ok(entry) => {
            let rules = contain::read(&net.router).await.ok();
            let entry6 = router_entry(net, &LOCKDOWN6).await.ok().flatten();
            (half(&entry, &mine, rules.map(|c| c.lockdown), now), half(&entry6, &mine6, rules.map(|c| c.lockdown6), now), true, rules.map(|c| c.lockdown))
        }
        Err(_) => {
            // The router does not answer: the registry's rows say what KAgent made, nothing is claimed about what is cut.
            let known = |r: &Option<BlockRow>| {
                let on = r.as_ref().filter(|r| r.expires > now);
                json!({"active": on.is_some(), "rule": null, "cut": null, "secondsLeft": null, "until": on.map(|r| r.expires), "blockId": on.map(|r| r.id.clone()), "madeByKAgent": on.map(|_| true)})
            };
            (known(&mine), known(&mine6), false, None)
        }
    };
    let top = if h4["active"] == true || h6["active"] != true { &h4 } else { &h6 };
    json!({
        "active": h4["active"] == true || h6["active"] == true,
        "cut": cut(&h4, &h6),
        "secondsLeft": top["secondsLeft"],
        "until": top["until"],
        "blockId": top["blockId"],
        "madeByKAgent": top["madeByKAgent"],
        "rule": rule,
        "routerOk": router_ok,
        "blockingEnabled": cfg.enabled,
        "minutes": limits,
        "ipv4": h4,
        "ipv6": h6,
    })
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
