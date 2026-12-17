//! Quarantine (docs/specs/network-guard.md sections 15.1 and 21.2): a LAN device's address goes into `kagent-quarantine` with a
//! timeout; the owner's raw rule drops its traffic to everything but the router. The same checks, caps, registry, journal and audit
//! as a block (`actions::commit`), with the never-QUARANTINE set in place of the never-block set.

use std::net::IpAddr;

use super::actions::{self, Done, Who, QUARANTINE};
use super::targets::{self, Prefix};
use super::{limits, view, BlockRequest, Guard, Plan, QUARANTINE_LIST};
use crate::net::mikrotik::Router;
use crate::net::{flows, Net};

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

impl Guard {
    /// Every check of a quarantine that can run before the request, in the order of section 5.1. `Err` is the reason, and nothing was
    /// sent but the reads of the facts.
    pub async fn plan_quarantine(&self, router: &Router, ip: IpAddr, req: &BlockRequest, now: i64) -> Result<Plan, String> {
        let cfg = self.config();
        limits::kill_switch(&cfg)?;
        router.writes_allowed()?;
        let ip = match ip {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).ok_or("the router's address list holds IPv4 only: an IPv6 device cannot be quarantined yet")?,
            v4 => v4,
        };
        if !flows::is_lan(&ip) {
            return Err(format!("{ip} is not a device on your LAN; a public address is blocked, not quarantined"));
        }
        let target = Prefix::of(ip);
        let secs = limits::expiry(req.minutes, req.timeout.as_deref(), &cfg)?;
        let Some(registry) = &self.registry else {
            return Err("the guard's registry (net.sqlite) cannot be opened, so the caps cannot be checked; nothing was sent to the router".into());
        };
        limits::check_caps(&registry.counts(now), &cfg)?;
        let mut facts = self.facts(router, registry).await?;
        // The owner's never-QUARANTINE list takes the place of the never-block list; the router, gateway, DNS and this PC stay.
        facts.owner = registry.list("never_quarantine").iter().filter_map(|v| Prefix::parse(v).ok()).collect();
        targets::check_facts(&target, &facts).map_err(|e| e.replace("never blocked", "never quarantined").replace("never-block list", "never-quarantine list"))?;
        let existing = router.get_where("/ip/firewall/address-list", &[("list", QUARANTINE_LIST), ("address", &target.render())]).await.map_err(|e| format!("could not read the quarantine list ({e:#}); nothing was sent"))?;
        if existing.as_array().is_some_and(|a| !a.is_empty()) {
            return Err(format!("{} is already quarantined; release it first to change the time", target.render()));
        }
        let reason = if req.reason.trim().is_empty() { "quarantined by the owner" } else { req.reason.trim() };
        Ok(Plan { target, secs, timeout: limits::render(secs), comment: limits::comment(reason) })
    }
}

/// A device named by an address, a MAC or a host name that is exactly one device.
pub fn resolve(net: &Net, device: &str) -> Result<IpAddr, String> {
    view::resolve(net, device)
}

/// Quarantine one device. `Err` is a refusal and nothing was written to the router.
pub async fn quarantine(net: &Net, device: &str, req: &BlockRequest, who: &Who) -> Result<Done, String> {
    let ip = resolve(net, device)?;
    let _one = net.guard.block_lock.lock().await;
    let now = now();
    let plan = net.guard.plan_quarantine(&net.router, ip, req, now).await?;
    limits::kill_switch(&net.guard.config())?;
    Ok(actions::commit(net, &plan, req, &QUARANTINE, who, now).await)
}
