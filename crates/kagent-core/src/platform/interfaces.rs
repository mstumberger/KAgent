//! The network interfaces of this machine (platform.md section 5), the same on every distribution: `getifaddrs` and `/proc/net/route`. No
//! program is started; a read that fails gives nothing.

use std::ffi::CStr;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// One address of an interface that is up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub interface: String,
    pub address: IpAddr,
}

/// Every IPv4 and IPv6 address of every interface that is up, loopback too.
pub fn addresses() -> Vec<Address> {
    let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `getifaddrs` writes the head of a list it allocates; it is freed below, once.
    if unsafe { libc::getifaddrs(&mut first) } != 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut next = first;
    while !next.is_null() {
        // SAFETY: `next` is an entry of the list, which lives until `freeifaddrs`.
        let entry = unsafe { &*next };
        next = entry.ifa_next;
        if entry.ifa_flags & libc::IFF_UP as libc::c_uint == 0 || entry.ifa_name.is_null() {
            continue;
        }
        // SAFETY: the address pointer of an entry is null or points to the structure its family names.
        let Some(address) = (unsafe { ip_of(entry.ifa_addr) }) else {
            continue;
        };
        // SAFETY: `ifa_name` is a NUL-terminated string of the entry.
        let interface = unsafe { CStr::from_ptr(entry.ifa_name) }.to_string_lossy().into_owned();
        out.push(Address { interface, address });
    }
    // SAFETY: the head `getifaddrs` gave; no reference into the list is left.
    unsafe { libc::freeifaddrs(first) };
    out
}

/// # Safety
/// `address` is null or points to a socket address of the size its family has.
unsafe fn ip_of(address: *const libc::sockaddr) -> Option<IpAddr> {
    if address.is_null() {
        return None;
    }
    match i32::from((*address).sa_family) {
        libc::AF_INET => {
            let v4 = std::ptr::read_unaligned(address.cast::<libc::sockaddr_in>());
            Some(IpAddr::V4(Ipv4Addr::from(u32::from_be(v4.sin_addr.s_addr))))
        }
        libc::AF_INET6 => {
            let v6 = std::ptr::read_unaligned(address.cast::<libc::sockaddr_in6>());
            Some(IpAddr::V6(Ipv6Addr::from(v6.sin6_addr.s6_addr)))
        }
        _ => None,
    }
}

/// The interfaces that hold a default route, the lowest metric first.
pub fn default_routes() -> Vec<String> {
    std::fs::read_to_string("/proc/net/route").map(|table| parse_default_routes(&table)).unwrap_or_default()
}

/// `/proc/net/route`: `Iface Destination Gateway Flags RefCnt Use Metric Mask ...`. A default route has destination and mask 0 and is up.
pub fn parse_default_routes(table: &str) -> Vec<String> {
    let mut found: Vec<(u32, &str)> = table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let up = u32::from_str_radix(f.get(3)?, 16).ok()? & u32::from(libc::RTF_UP) != 0;
            let default = *f.get(1)? == "00000000" && *f.get(7)? == "00000000";
            (up && default).then(|| f.get(6)?.parse().ok().map(|metric| (metric, f[0]))).flatten()
        })
        .collect();
    found.sort_by_key(|(metric, _)| *metric);
    let mut out: Vec<String> = Vec::new();
    for (_, name) in found {
        if !out.iter().any(|n| n == name) {
            out.push(name.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Recorded from a machine with one LAN card and many container bridges (most bridge lines left out).
    const ONE_DEFAULT: &str = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT
enp5s0\t00000000\t0100A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0
lxcbr0\t0003000A\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0
enp5s0\t0000A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0
docker0\t0063A8C0\t00000000\t0001\t0\t0\t0\tF0FFFFFF\t0\t0\t0
virbr0\t007AA8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0
";

    #[test]
    fn the_default_route_is_the_one_with_destination_and_mask_zero() {
        assert_eq!(parse_default_routes(ONE_DEFAULT), ["enp5s0"]);
    }

    /// From documentation, not recorded: two cards, and a VPN that routes half of everything by a mask of its own.
    #[test]
    fn several_defaults_come_by_metric_and_a_half_route_or_a_down_one_is_none() {
        let table = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask
wlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000
tun0\t00000000\t0100080A\t0003\t0\t0\t0\t00000080
eth1\t00000000\t0100000A\t0002\t0\t0\t1\t00000000
eth0\t00000000\t0100A8C0\t0003\t0\t0\t100\t00000000
eth0\t00000000\t0200A8C0\t0003\t0\t0\t700\t00000000
";
        assert_eq!(parse_default_routes(table), ["eth0", "wlan0"]);
        assert!(parse_default_routes("").is_empty());
    }

    #[test]
    fn this_machine_lists_its_loopback_address() {
        assert!(addresses().iter().any(|a| a.address.is_loopback()));
    }
}
