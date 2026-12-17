//! The network guard (docs/specs/network-guard.md): what may be blocked at the router, how long, how often, and whether blocking is
//! switched on at all. Every check runs in the daemon when a block is made, whoever asks (S-01 to S-07); a model being told is not
//! the enforcement.

pub mod actions;
pub mod capture_http;
pub mod clean;
pub mod conns;
pub mod contain;
pub mod detect;
pub mod dns_tool;
pub mod dnsnames;
pub mod dnsparse;
pub mod dnsq;
pub mod http;
pub mod http_owner;
pub mod qtools;
pub mod limits;
pub mod lockdown;
pub mod owner;
pub mod procs;
pub mod quarantine;
pub mod readback;
pub mod rates;
pub mod reconcile;
pub mod registry;
pub mod rules;
pub mod settings;
pub mod sniff;
mod sniff_end;
pub mod sniff_router;
pub mod targets;
pub mod tools;
pub mod tzsp;
pub mod view;

#[cfg(test)]
pub mod fake;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_actions;
#[cfg(test)]
mod tests_closed;
#[cfg(test)]
mod tests_dns;
#[cfg(test)]
mod tests_dns2;
#[cfg(test)]
mod tests_parse;
#[cfg(test)]
mod tests_live;
#[cfg(test)]
mod tests_lockdown;
#[cfg(test)]
mod tests_lockdown6;
#[cfg(test)]
mod tests_halves;
#[cfg(test)]
mod tests_names;
#[cfg(test)]
mod tests_owner;
#[cfg(test)]
mod tests_rules;
#[cfg(test)]
mod tests_text;
#[cfg(test)]
mod tests_tls;
#[cfg(test)]
mod tests_undo;

use std::net::IpAddr;
use std::path::Path;
use std::sync::{Arc, RwLock};

use kagent_core::audit::AuditLog;
use kagent_core::journal::ChangeJournal;

use serde_json::Value;

use super::mikrotik::Router;
use dnsnames::NameStore;
use registry::Registry;
use settings::{BlockingConfig, Detect};
use targets::{Facts, Prefix};

/// The list KAgent blocks addresses in; the owner's raw rule drops it (network-guard.md section 18).
pub const BLOCK_LIST: &str = "kagent-block";
/// The list of quarantined devices (network-guard.md section 15.1, 21.2).
pub const QUARANTINE_LIST: &str = "kagent-quarantine";
/// The lockdown's list: one entry `0.0.0.0/0` that the owner's forward rule matches (network-guard.md section 22).
pub const LOCKDOWN_LIST: &str = "kagent-lockdown";

pub struct Guard {
    cfg: RwLock<BlockingConfig>,
    pub registry: Option<Registry>,
    /// The router's DNS cache names per remote address (N2).
    pub names: Option<NameStore>,
    /// The last interface read, for the rates (N3).
    pub rates: rates::Last,
    /// `/proc`, where this PC's sockets and their owners are read (a test folder in tests).
    pub proc_root: RwLock<std::path::PathBuf>,
    detect: RwLock<Detect>,
    /// The change journal and the audit log every router change is written to (S-10), attached at start.
    journal: RwLock<Option<Arc<ChangeJournal>>>,
    audit: RwLock<Option<Arc<AuditLog>>>,
    /// One block at a time, from the first check to the registry row: the caps and the duplicate check cannot race (`actions::block`).
    pub block_lock: tokio::sync::Mutex<()>,
    /// Entries of KAgent's lists that KAgent did not make, as the last reconcile saw them (section 21.4).
    pub unknown: RwLock<Vec<Value>>,
    /// The DNS sessions of the router's sniffer and their table (N9, section 23).
    pub sniff: sniff::Sniffer,
    /// Until when the detection rules are paused (unix seconds, 0 for not paused; section 21.1).
    pub pause_until: std::sync::atomic::AtomicI64,
    /// This PC's addresses and resolvers in tests (the real ones are read from `/proc` and `/etc`).
    #[cfg(test)]
    pub local: std::sync::Mutex<Option<(Vec<IpAddr>, Vec<IpAddr>)>>,
}

/// What a caller asks to block (a tool's input, a route's body).
#[derive(Debug, Clone, Default)]
pub struct BlockRequest {
    pub address: String,
    pub minutes: Option<i64>,
    /// The older RouterOS duration (`90m`), accepted for one release.
    pub timeout: Option<String>,
    pub reason: String,
    /// The alert the owner clicked, kept in the registry and the audit record.
    pub alert_id: Option<String>,
}

/// A block that passed every check before the request: what is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub target: Prefix,
    pub secs: u64,
    /// The router's timeout string, rendered by KAgent.
    pub timeout: String,
    pub comment: String,
}

impl Guard {
    pub fn new(data_dir: &Path) -> Self {
        let registry = Registry::open(&data_dir.join("net.sqlite")).map_err(|e| tracing::warn!("network guard registry: {e:#}")).ok();
        Self {
            cfg: RwLock::new(BlockingConfig::default()),
            registry,
            names: NameStore::open(&data_dir.join("net.sqlite")).map_err(|e| tracing::warn!("network guard names: {e:#}")).ok(),
            rates: Default::default(),
            proc_root: RwLock::new("/proc".into()),
            detect: Default::default(),
            journal: Default::default(),
            audit: Default::default(),
            block_lock: Default::default(),
            unknown: Default::default(),
            pause_until: Default::default(),
            sniff: sniff::Sniffer::new(data_dir),
            #[cfg(test)]
            local: Default::default(),
        }
    }

    /// The owner's settings (`netguard.blocking`), at start and after every change.
    pub fn set_config(&self, cfg: BlockingConfig) {
        *self.cfg.write().unwrap() = cfg;
    }

    pub fn config(&self) -> BlockingConfig {
        self.cfg.read().unwrap().clone()
    }

    /// The detection settings (`netguard.enabled`, `detection`, `retentionDays.names`), at start and after every change.
    pub fn set_detect(&self, d: Detect) {
        *self.detect.write().unwrap() = d;
    }

    pub fn detect(&self) -> Detect {
        self.detect.read().unwrap().clone()
    }

    pub fn attach(&self, journal: Arc<ChangeJournal>, audit: Arc<AuditLog>) {
        *self.journal.write().unwrap() = Some(journal);
        *self.audit.write().unwrap() = Some(audit);
    }

    pub fn journal(&self) -> Option<Arc<ChangeJournal>> {
        self.journal.read().unwrap().clone()
    }

    pub fn audit(&self) -> Option<Arc<AuditLog>> {
        self.audit.read().unwrap().clone()
    }

    pub(super) fn local(&self) -> Result<(Vec<IpAddr>, Vec<IpAddr>), String> {
        #[cfg(test)]
        if let Some(l) = self.local.lock().unwrap().clone() {
            return Ok(l);
        }
        targets::read_local()
    }

    /// Every check of a block that can run before the request, in the spec's order (section 5.1): the kill switch, HTTPS, the target,
    /// the expiry, the caps, the never-block set from the router's facts, a duplicate. `Err` is the reason, and nothing was sent but the
    /// reads of the facts.
    pub async fn plan_block(&self, router: &Router, req: &BlockRequest, now: i64) -> Result<Plan, String> {
        let cfg = self.config();
        limits::kill_switch(&cfg)?;
        router.writes_allowed()?;
        let target = Prefix::parse(&req.address)?;
        targets::check_built_in(&target)?;
        targets::check_width(&target)?;
        let secs = limits::expiry(req.minutes, req.timeout.as_deref(), &cfg)?;
        let Some(registry) = &self.registry else {
            return Err("the guard's registry (net.sqlite) cannot be opened, so the caps cannot be checked; nothing was sent to the router".into());
        };
        limits::check_caps(&registry.counts(now), &cfg)?;
        let facts = self.facts(router, registry).await?;
        targets::check_facts(&target, &facts)?;
        let existing = router.get_where("/ip/firewall/address-list", &[("list", BLOCK_LIST), ("address", &target.render())]).await.map_err(|e| format!("could not read the block list ({e:#}); nothing was sent"))?;
        if let Some(e) = existing.as_array().and_then(|a| a.first()) {
            let left = clean::line(e.get("timeout").and_then(Value::as_str).unwrap_or("no timeout"), clean::OTHER);
            return Err(format!("{} is already blocked ({left} left); unblock it first to change the block", target.render()));
        }
        Ok(Plan { target, secs, timeout: limits::render(secs), comment: limits::comment(&req.reason) })
    }

    /// The never-block set's facts (section 4.2), read at every block. A failed read refuses the block: fail closed.
    pub(super) async fn facts(&self, router: &Router, registry: &Registry) -> Result<Facts, String> {
        let unread = |e: anyhow::Error| format!("could not read the router's own addresses, gateways and DNS servers ({e:#}), so the never-block check cannot run; nothing was sent");
        let addresses = router.get("/ip/address").await.map_err(unread)?;
        let routes = router.get("/ip/route").await.map_err(unread)?;
        let dns = router.get("/ip/dns").await.map_err(unread)?;
        let shape = |e: String| format!("{e}, so the never-block check cannot run; nothing was sent");
        let mut rf = targets::router_facts(&addresses, &routes, &dns).map_err(shape)?;
        if let Some(host) = rf.doh_host.take() {
            // The DoH server named by a host name: its addresses from the router's DNS cache (one filtered read). Unknown: refuse, the
            // address of the server the whole house resolves through must never be blocked.
            let cache = router.get_where("/ip/dns/cache", &[("name", host.as_str())]).await.map_err(unread)?;
            rf.doh = targets::cache_addresses(&cache);
            if rf.doh.is_empty() {
                return Err(format!("the router resolves names over HTTPS through '{}', whose address is not in the router's DNS cache, so KAgent cannot keep it off the block list; nothing was sent", clean::line(&host, clean::HOST)));
            }
        }
        let (local, resolvers) = self.local().map_err(shape)?;
        let cfg = router.cfg.lock().unwrap().clone();
        let configured = [targets::host_ip(&cfg.host), targets::host_ip(&cfg.honeypot_ip)].into_iter().flatten().collect();
        let owner = registry.list("never_block").iter().filter_map(|v| Prefix::parse(v).ok()).collect();
        Ok(Facts { router: rf.router, gateways: rf.gateways, peers: rf.peers, dns: rf.dns, doh: rf.doh, local, resolvers, configured, owner })
    }
}
