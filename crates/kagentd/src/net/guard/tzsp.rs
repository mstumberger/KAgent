//! TZSP and the frame inside it, down to a DNS question (docs/specs/network-guard.md section 23.7). Every byte comes from the network
//! and is hostile: each read is bounds-checked, nothing recurses, nothing allocates but the names of `dnsparse`, and the time is linear
//! in the datagram. Layout from documentation, not recorded: TZSP from Wikipedia ("TZSP"), Ethernet II with 802.1Q/802.1ad tags, IPv4
//! (RFC 791), IPv6 (RFC 8200), UDP (RFC 768).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use super::dnsparse::{self, Question};

/// The router streams to this UDP port by default (MikroTik packet sniffer page).
pub const PORT: u16 = 37008;
/// At most this many TZSP tags before the frame.
const MAX_TAGS: usize = 64;

/// The DNS questions of one datagram and who sent them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub src: IpAddr,
    pub questions: Vec<Question>,
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]))
}

/// The encapsulated frame of a TZSP datagram: version 1, type 0 (a received packet), encapsulation 1 (Ethernet); the tags skipped.
pub fn frame(d: &[u8]) -> Option<&[u8]> {
    if d.len() < 5 || d[0] != 1 || d[1] != 0 || u16_at(d, 2)? != 1 {
        return None;
    }
    let mut i = 4;
    for _ in 0..MAX_TAGS {
        match *d.get(i)? {
            0 => i += 1,
            1 => return d.get(i + 1..),
            _ => i += 2 + *d.get(i + 1)? as usize,
        }
    }
    None
}

/// The UDP payload of a frame to port 53 and its source address. Fragments, IPv6 extension headers and anything that does not fit are
/// dropped.
pub fn udp_dns(f: &[u8]) -> Option<(IpAddr, &[u8])> {
    let mut i = 12;
    let mut ethertype = u16_at(f, i)?;
    for _ in 0..2 {
        if ethertype == 0x8100 || ethertype == 0x88a8 {
            i += 4;
            ethertype = u16_at(f, i)?;
        }
    }
    let ip = f.get(i + 2..)?;
    let (src, udp) = match ethertype {
        0x0800 => {
            let first = *ip.first()?;
            let ihl = usize::from(first & 0x0f) * 4;
            if first >> 4 != 4 || ihl < 20 || *ip.get(9)? != 17 {
                return None;
            }
            // More fragments, or an offset: a piece of a datagram, never read.
            if u16_at(ip, 6)? & 0x3fff != 0 {
                return None;
            }
            let total = usize::from(u16_at(ip, 2)?);
            let body = ip.get(ihl..total.min(ip.len()))?;
            (IpAddr::V4(Ipv4Addr::new(ip[12], ip[13], ip[14], ip[15])), body)
        }
        0x86dd => {
            if *ip.first()? >> 4 != 6 || *ip.get(6)? != 17 {
                return None;
            }
            let src: [u8; 16] = ip.get(8..24)?.try_into().ok()?;
            let len = usize::from(u16_at(ip, 4)?);
            let body = ip.get(40..(40 + len).min(ip.len()))?;
            (IpAddr::V6(Ipv6Addr::from(src)), body)
        }
        _ => return None,
    };
    if u16_at(udp, 2)? != 53 {
        return None;
    }
    let len = usize::from(u16_at(udp, 4)?);
    if len < 8 {
        return None;
    }
    Some((src, udp.get(8..len.min(udp.len()))?))
}

/// One TZSP datagram to the DNS questions it carries, or nothing.
pub fn parse(d: &[u8]) -> Option<Query> {
    let (src, dns) = udp_dns(frame(d)?)?;
    let questions = dnsparse::questions(dns)?;
    Some(Query { src, questions })
}

#[cfg(test)]
pub mod build {
    //! Frames built from the documented layouts, for the tests (from documentation, not recorded).

    /// A DNS query for `name` of `qtype`, with id 0x1234.
    pub fn dns(name: &str, qtype: u16) -> Vec<u8> {
        let mut d = vec![0x12, 0x34, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
        for l in name.split('.').filter(|l| !l.is_empty()) {
            d.push(l.len() as u8);
            d.extend_from_slice(l.as_bytes());
        }
        d.push(0);
        d.extend_from_slice(&qtype.to_be_bytes());
        d.extend_from_slice(&[0, 1]);
        d
    }

    /// Ethernet II, IPv4 from `src` to 192.0.2.53, UDP 40000 -> 53, then `payload`; with `vlan` an 802.1Q tag.
    pub fn ipv4(src: [u8; 4], payload: &[u8], vlan: bool) -> Vec<u8> {
        let mut f = vec![0xaa; 6];
        f.extend_from_slice(&[0xbb; 6]);
        if vlan {
            f.extend_from_slice(&[0x81, 0x00, 0x00, 0x0a]);
        }
        f.extend_from_slice(&[0x08, 0x00]);
        let udp_len = 8 + payload.len();
        let total = 20 + udp_len;
        f.extend_from_slice(&[0x45, 0, (total >> 8) as u8, total as u8, 0, 0, 0x40, 0, 64, 17, 0, 0]);
        f.extend_from_slice(&src);
        f.extend_from_slice(&[192, 0, 2, 53]);
        f.extend_from_slice(&[0x9c, 0x40, 0, 53, (udp_len >> 8) as u8, udp_len as u8, 0, 0]);
        f.extend_from_slice(payload);
        f
    }

    /// Ethernet II, IPv6 from `src` (documentation range) to 2001:db8::53, UDP to 53.
    pub fn ipv6(src: [u8; 16], payload: &[u8]) -> Vec<u8> {
        let mut f = vec![0xaa; 6];
        f.extend_from_slice(&[0xbb; 6]);
        f.extend_from_slice(&[0x86, 0xdd]);
        let udp_len = 8 + payload.len();
        f.extend_from_slice(&[0x60, 0, 0, 0, (udp_len >> 8) as u8, udp_len as u8, 17, 64]);
        f.extend_from_slice(&src);
        f.extend_from_slice(&[0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x53]);
        f.extend_from_slice(&[0x9c, 0x40, 0, 53, (udp_len >> 8) as u8, udp_len as u8, 0, 0]);
        f.extend_from_slice(payload);
        f
    }

    /// TZSP version 1, received, Ethernet; a padding tag and an RX_FRAME_LENGTH tag, then END, then the frame.
    pub fn tzsp(frame: &[u8]) -> Vec<u8> {
        let mut d = vec![1, 0, 0, 1, 0, 41, 2, 0, 60, 1];
        d.extend_from_slice(frame);
        d
    }
}
