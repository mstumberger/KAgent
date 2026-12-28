//! The addresses the settings page may suggest (remote.md section 6.5). Only a suggestion: what is saved is checked as always. Every
//! address is offered for the modes whose own check (`check`) takes it and for no other.

use std::net::IpAddr;

use serde::Serialize;

use super::{check, classify, AddressClass, Around, Mode, RemoteSection, ACKNOWLEDGEMENT};
use crate::platform::interfaces::Address;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Lan,
    Vpn,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Candidate {
    pub address: IpAddr,
    pub interface: String,
    pub kind: Kind,
    /// The one of its kind the page fills in; never one of kind `other`.
    pub preferred: bool,
    pub modes: Vec<Mode>,
}

/// Bridges and virtual interfaces of containers and virtual machines: no phone comes through them.
const NEVER: [&str; 13] = ["docker", "br-", "virbr", "lxcbr", "lxdbr", "incusbr", "veth", "podman", "cni", "flannel", "cali", "vnet", "vmnet"];
const VPN: [&str; 3] = ["wg", "tailscale", "tun"];

fn starts_with_any(name: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|p| name.starts_with(p))
}

fn left_out(name: &str) -> bool {
    name == "lo" || name.starts_with("vboxnet") || starts_with_any(name, &NEVER)
}

/// The modes the Gateway would start in on `address`, by its own check with everything else as it should be.
fn accepted(address: IpAddr, around: Around) -> Vec<Mode> {
    let takes = |mode: &Mode| {
        let section = RemoteSection { mode: *mode, address: address.to_string(), public_acknowledgement: ACKNOWLEDGEMENT.into(), ..Default::default() };
        check(&section, around).is_ok()
    };
    [Mode::Lan, Mode::Vpn, Mode::Public].into_iter().filter(takes).collect()
}

fn candidate(a: &Address, around: Around) -> Option<Candidate> {
    let class = classify(a.address);
    if left_out(&a.interface) || class == AddressClass::Loopback {
        return None;
    }
    let modes = accepted(a.address, around);
    if modes.is_empty() {
        return None;
    }
    let kind = match class {
        _ if starts_with_any(&a.interface, &VPN) => Kind::Vpn,
        AddressClass::CarrierShared => Kind::Vpn,
        AddressClass::Private => Kind::Lan,
        _ => Kind::Other,
    };
    Some(Candidate { address: a.address, interface: a.interface.clone(), kind, preferred: false, modes })
}

/// The interface all candidates of `kind` are on, when there is exactly one.
fn only_interface(all: &[Candidate], kind: Kind) -> Option<String> {
    let mut names = all.iter().filter(|c| c.kind == kind).map(|c| &c.interface);
    let first = names.next()?;
    names.all(|n| n == first).then(|| first.clone())
}

/// `addresses` of the interfaces that are up, `default_routes` by metric. In order: `lan`, `vpn`, `other`, IPv4 before IPv6, by interface.
pub fn candidates(addresses: &[Address], default_routes: &[String], around: Around) -> Vec<Candidate> {
    let mut all: Vec<Candidate> = addresses.iter().filter_map(|a| candidate(a, around)).collect();
    all.sort_by(|a, b| (a.kind, a.address.is_ipv6(), &a.interface, a.address).cmp(&(b.kind, b.address.is_ipv6(), &b.interface, b.address)));
    all.dedup_by(|a, b| a.address == b.address && a.interface == b.interface);
    let lan_on = |name: &String| all.iter().any(|c| c.kind == Kind::Lan && &c.interface == name);
    let lan = default_routes.iter().find(|name| lan_on(name)).cloned().or_else(|| only_interface(&all, Kind::Lan));
    let vpn = only_interface(&all, Kind::Vpn);
    for (kind, name) in [(Kind::Lan, lan), (Kind::Vpn, vpn)] {
        // The order puts IPv4 first.
        if let Some(best) = all.iter_mut().find(|c| c.kind == kind && Some(&c.interface) == name.as_ref()) {
            best.preferred = true;
        }
    }
    all
}

/// The candidates of this machine, read now.
pub fn of_this_machine() -> Vec<Candidate> {
    use crate::platform::interfaces::{addresses, default_routes};
    candidates(&addresses(), &default_routes(), Around::of_this_process())
}

#[cfg(test)]
#[path = "suggest_tests.rs"]
mod tests;
