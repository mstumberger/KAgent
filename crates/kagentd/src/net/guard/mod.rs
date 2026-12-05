//! The network guard (docs/specs/network-guard.md): what may be blocked at the router, how long, how often, and whether blocking is
//! switched on at all. Every check runs in the daemon when a block is made, whoever asks (S-01 to S-07); a model being told is not
//! the enforcement.

pub mod actions;
pub mod clean;
pub mod limits;
pub mod registry;
pub mod settings;
pub mod targets;

#[cfg(test)]
pub mod fake;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_actions;
#[cfg(test)]
mod tests_text;
#[cfg(test)]
mod tests_tls;

use std::net::IpAddr;
use std::path::Path;
use std::sync::{Arc, RwLock};

use kagent_core::audit::AuditLog;
use kagent_core::journal::ChangeJournal;

use serde_json::Value;

use super::mikrotik::Router;
use registry::Registry;
use settings::BlockingConfig;
use targets::{Facts, Prefix};

/// The list KAgent blocks addresses in; the owner's raw rule drops it (network-guard.md section 18).
pub const BLOCK_LIST: &str = "kagent-block";

pub struct Guard {
    cfg: RwLock<BlockingConfig>,
    pub registry: Option<Registry>,
    /// The change journal and the audit log every router change is written to (S-10), attached at start.
    journal: RwLock<Option<Arc<ChangeJournal>>>,
    audit: RwLock<Option<Arc<AuditLog>>>,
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
            journal: Default::default(),
            audit: Default::default(),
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

    fn local(&self) -> (Vec<IpAddr>, Vec<IpAddr>) {
        #[cfg(test)]
        if let Some(l) = self.local.lock().unwrap().clone() {
            return l;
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
            let left = e.get("timeout").and_then(Value::as_str).unwrap_or("no timeout");
            return Err(format!("{} is already blocked ({left} left); unblock it first to change the block", target.render()));
        }
        Ok(Plan { target, secs, timeout: limits::render(secs), comment: limits::comment(&req.reason) })
    }

    /// The never-block set's facts (section 4.2), read at every block. A failed read refuses the block: fail closed.
    async fn facts(&self, router: &Router, registry: &Registry) -> Result<Facts, String> {
        let unread = |e: anyhow::Error| format!("could not read the router's own addresses, gateways and DNS servers ({e:#}), so the never-block check cannot run; nothing was sent");
        let addresses = router.get("/ip/address").await.map_err(unread)?;
        let routes = router.get("/ip/route").await.map_err(unread)?;
        let dns = router.get("/ip/dns").await.map_err(unread)?;
        let (router_ips, gateways, servers) = targets::router_facts(&addresses, &routes, &dns);
        let (local, resolvers) = self.local();
        let cfg = router.cfg.lock().unwrap().clone();
        let configured = [targets::host_ip(&cfg.host), targets::host_ip(&cfg.honeypot_ip)].into_iter().flatten().collect();
        let owner = registry.list("never_block").iter().filter_map(|v| Prefix::parse(v).ok()).collect();
        Ok(Facts { router: router_ips, gateways, dns: servers, local, resolvers, configured, owner })
    }
}
