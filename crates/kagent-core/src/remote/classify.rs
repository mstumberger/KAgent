//! The class of an address (remote.md section 4.2).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressClass {
    Wildcard,
    Loopback,
    Private,
    CarrierShared,
    LinkLocal,
    /// Multicast, reserved and broadcast addresses, the rest of `0.0.0.0/8`, the old site-local range.
    Other,
    Global,
}

/// The class of `ip`. An IPv4-mapped IPv6 address is judged as its IPv4 address.
pub fn classify(ip: IpAddr) -> AddressClass {
    match ip.to_canonical() {
        IpAddr::V4(v4) => of_v4(v4),
        IpAddr::V6(v6) => of_v6(v6),
    }
}

fn of_v4(ip: Ipv4Addr) -> AddressClass {
    let [a, b, ..] = ip.octets();
    match (a, b) {
        _ if ip.is_unspecified() => AddressClass::Wildcard,
        (0, _) => AddressClass::Other,
        (127, _) => AddressClass::Loopback,
        (10, _) | (172, 16..=31) | (192, 168) => AddressClass::Private,
        (100, 64..=127) => AddressClass::CarrierShared,
        (169, 254) => AddressClass::LinkLocal,
        (224..=255, _) => AddressClass::Other,
        _ => AddressClass::Global,
    }
}

fn of_v6(ip: Ipv6Addr) -> AddressClass {
    let first = ip.segments()[0];
    match first {
        _ if ip.is_unspecified() => AddressClass::Wildcard,
        _ if ip.is_loopback() => AddressClass::Loopback,
        0xfc00..=0xfdff => AddressClass::Private,
        0xfe80..=0xfebf => AddressClass::LinkLocal,
        0xfec0..=0xffff => AddressClass::Other, // the old site-local range, then multicast
        _ => AddressClass::Global,
    }
}
