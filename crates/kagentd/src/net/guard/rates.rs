//! Interface rates (docs/specs/network-guard.md section 11, F18): the router's `/interface` counters are totals, so a rate is the
//! difference between two reads over the time between them. The last read is kept in memory; the first call takes two reads a
//! moment apart. A counter that went down (an interface reset, a reboot) gives no rate for that interval, never a negative one.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use super::clean;
use crate::net::mikrotik::Router;

/// A sample older than this is not a rate of "now".
const MAX_AGE: Duration = Duration::from_secs(600);
/// Between the two reads of the first call.
pub const GAP: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Iface {
    pub kind: String,
    pub running: bool,
    pub rx: u64,
    pub tx: u64,
}

pub type Sample = BTreeMap<String, Iface>;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rate {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub running: bool,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    /// Bits per second over the interval; `None` when the counter went back.
    pub rx_bps: Option<u64>,
    pub tx_bps: Option<u64>,
}

fn n(e: &Value, k: &str) -> u64 {
    e.get(k).and_then(|v| v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64())).unwrap_or(0)
}

/// From `/interface` with `name,type,running,rx-byte,tx-byte`; the names are cleaned (an interface name is text a person set).
pub fn parse(v: &Value) -> Sample {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let name = clean::line(e.get("name")?.as_str()?, clean::HOST);
            let running = e.get("running").and_then(Value::as_str).is_none_or(|r| r == "true");
            Some((name, Iface { kind: clean::line(e.get("type").and_then(Value::as_str).unwrap_or(""), clean::HOST), running, rx: n(e, "rx-byte"), tx: n(e, "tx-byte") }))
        })
        .collect()
}

pub fn between(old: &Sample, new: &Sample, secs: f64) -> Vec<Rate> {
    let bps = |a: u64, b: u64| (b >= a && secs > 0.0).then(|| ((b - a) as f64 * 8.0 / secs).round() as u64);
    new.iter()
        .map(|(name, i)| {
            let o = old.get(name);
            Rate { name: name.clone(), kind: i.kind.clone(), running: i.running, rx_bytes: i.rx, tx_bytes: i.tx, rx_bps: o.and_then(|o| bps(o.rx, i.rx)), tx_bps: o.and_then(|o| bps(o.tx, i.tx)) }
        })
        .collect()
}

#[derive(Default)]
pub struct Last(Mutex<Option<(Instant, Sample)>>);

async fn read(router: &Router) -> Result<Sample, String> {
    router.get_where("/interface", &[(".proplist", "name,type,running,rx-byte,tx-byte")]).await.map(|v| parse(&v)).map_err(|e| format!("the router's interfaces could not be read: {e:#}"))
}

impl Last {
    /// The rates now. `gap` is the wait of a first call (the tests use a few milliseconds).
    pub async fn rates(&self, router: &Router, gap: Duration) -> Result<Vec<Rate>, String> {
        let prev = self.0.lock().unwrap().clone().filter(|(at, _)| at.elapsed() >= Duration::from_millis(500) && at.elapsed() <= MAX_AGE);
        let (at, old) = match prev {
            Some(p) => p,
            None => {
                let first = (Instant::now(), read(router).await?);
                tokio::time::sleep(gap).await;
                first
            }
        };
        let new = read(router).await?;
        let out = between(&old, &new, at.elapsed().as_secs_f64());
        *self.0.lock().unwrap() = Some((Instant::now(), new));
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_rate_is_the_difference_over_the_time_and_a_reset_counter_has_none() {
        // From documentation, not recorded: `/interface` rows, all values strings.
        let a = parse(&json!([{"name": "ether1", "type": "ether", "running": "true", "rx-byte": "1000", "tx-byte": "5000"}, {"name": "bridge", "type": "bridge", "running": "true", "rx-byte": "900", "tx-byte": "10"}, {"name": "ether2\nx", "running": "false"}]));
        let b = parse(&json!([{"name": "ether1", "type": "ether", "running": "true", "rx-byte": "126000", "tx-byte": "5000"}, {"name": "bridge", "type": "bridge", "running": "true", "rx-byte": "100", "tx-byte": "10"}, {"name": "pppoe-out1", "type": "pppoe-out", "rx-byte": "7", "tx-byte": "7"}]));
        assert!(a.contains_key("ether2 x"), "names are cleaned");
        let r = between(&a, &b, 10.0);
        let by = |n: &str| r.iter().find(|x| x.name == n).unwrap().clone();
        assert_eq!((by("ether1").rx_bps, by("ether1").tx_bps), (Some(100_000), Some(0)), "125000 bytes in 10 s is 100 kbit/s");
        assert_eq!(by("bridge").rx_bps, None, "the counter went back");
        assert_eq!(by("pppoe-out1").rx_bps, None, "a new interface has no earlier read");
    }
}
