//! The guard's part of the collector and the poll (docs/specs/network-guard.md section 10): the rules over each finished bucket, the
//! router's DNS cache read with the poll every 2 minutes, and the containment check. Everything here only reads the router.

use std::collections::HashMap;

use super::clean;
use super::dnsnames;
use super::rules::{self, Inputs, Trusted, Uploads};
use super::targets::Prefix;
use super::contain;
use crate::net::store::Agg;
use crate::net::Net;

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

impl Net {
    /// The guard's rules over one finished bucket; each hit goes through the alert manager (dedupe, cooldown) and never triggers an
    /// action (S-22).
    pub(crate) fn guard_rules(&self, bucket: i64, agg: &Agg, uploads: &Uploads) {
        let d = self.guard.detect();
        let (Some(store), Some(registry)) = (&self.store, &self.guard.registry) else { return };
        if !d.enabled || self.guard.paused(now()) {
            return;
        }
        let trusted = Trusted::new(&registry.list("trusted"));
        // The lockdown's `0.0.0.0/0` is no block: it would make every address a leak (section 22.7).
        let blocks: Vec<(Prefix, i64)> = registry.active_rows(now()).iter().filter(|r| r.list != super::LOCKDOWN_LIST).filter_map(|r| Prefix::parse(&r.target).ok().map(|p| (p, r.created))).collect();
        let hosts: HashMap<String, String> = store.devices().iter().map(|v| (v["ip"].as_str().unwrap_or("").to_string(), clean::line(v["hostname"].as_str().unwrap_or(""), clean::HOST))).collect();
        let names = |addr: &str| self.guard.names.as_ref().map(|n| n.names(addr)).unwrap_or_default();
        let first = |dev: &str, net: &str| store.first_seen_dest(dev, net, bucket);
        let host = |ip: &str| hosts.get(ip).cloned().unwrap_or_default();
        let inp = Inputs { cfg: &d.cfg, trusted: &trusted, names: &names, blocks: &blocks, dest_first_seen: &first, host: &host };
        for h in rules::flow_hits(agg, uploads, bucket, &inp) {
            self.alerts.hit(h);
        }
    }

    /// The poll's guard work: the DNS cache (names for the rules and the view), then, when blocking is on, the containment check.
    pub(crate) async fn guard_poll(&self) {
        let d = self.guard.detect();
        self.reconcile().await;
        // A sniffer KAgent left running (a crash, a router that did not answer the stop) is stopped; the owner's never (section 23.4).
        self.dns_cleanup().await;
        if let Some(q) = &self.guard.sniff.store {
            q.prune(now(), d.dns.retention_hours, super::dnsq::MAX_ROWS);
        }
        if let Some(names) = &self.guard.names {
            match self.router.get_where("/ip/dns/cache", &[(".proplist", "name,type,data")]).await {
                Ok(v) => {
                    if let Err(e) = names.record(&dnsnames::parse_cache(&v), now()) {
                        tracing::warn!("dns names: {e:#}");
                    }
                    names.prune(now(), d.names_days);
                }
                Err(e) => tracing::debug!("router DNS cache not read: {e:#}"),
            }
        }
        if d.enabled && self.guard.config().enabled && !d.cfg.disabled.iter().any(|r| r == "guard-containment-missing") {
            match contain::read(&self.router).await {
                Ok(c) => {
                    if let Some(h) = contain::missing_hit(&c) {
                        self.alerts.hit_standing(h, "");
                    }
                }
                Err(e) => tracing::debug!("router firewall rules not read: {e:#}"),
            }
        }
    }
}
