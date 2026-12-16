//! The packets of `net_capture`, parsed in memory (priv-ops.md section 9.2). Every byte is hostile: each read is bounds-checked,
//! nothing recurses, nothing allocates by a length read from the packet, and the time is linear in the packet. Only headers are read:
//! the addresses, the protocol, the two ports, the lengths, and the question of a DNS query. Layouts from documentation, not recorded:
//! IPv4 (RFC 791), IPv6 (RFC 8200), TCP (RFC 793), UDP (RFC 768), DNS (RFC 1035 sections 4.1.1, 4.1.2 and 4.1.4).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// The ethertypes a `SOCK_DGRAM` packet socket hands over with the packet.
pub const ETH_IPV4: u16 = 0x0800;
pub const ETH_IPV6: u16 = 0x86dd;
/// At most this many questions of one query are read.
pub const MAX_QUESTIONS: usize = 4;
/// A name is cut at this many characters after it is written out.
pub const MAX_NAME: usize = 253;
const MAX_JUMPS: usize = 16;
const MAX_WIRE: usize = 255;

/// The headers of one packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packet {
    pub src: IpAddr,
    pub dst: IpAddr,
    /// The IP protocol number (6 TCP, 17 UDP, 1 ICMP, 58 ICMPv6, ...).
    pub proto: u8,
    /// 0 when the packet carries no TCP or UDP header this parser reads (another protocol, a later fragment, an extension header).
    pub sport: u16,
    pub dport: u16,
    /// The IP length from the header (IPv4 total length, IPv6 40 + payload length): what the packet weighed on the wire.
    pub ip_len: u32,
    /// Where the transport header starts in the packet, when it is there (`None` without ports).
    l4: Option<usize>,
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(i)?, *b.get(i.checked_add(1)?)?]))
}

/// The headers of a network-layer packet of the given ethertype, or nothing.
pub fn packet(ethertype: u16, p: &[u8]) -> Option<Packet> {
    let (src, dst, proto, ip_len, l4) = match ethertype {
        ETH_IPV4 => {
            let first = *p.first()?;
            let ihl = usize::from(first & 0x0f) * 4;
            if first >> 4 != 4 || ihl < 20 || p.len() < ihl {
                return None;
            }
            let src = IpAddr::V4(Ipv4Addr::new(p[12], p[13], p[14], p[15]));
            let dst = IpAddr::V4(Ipv4Addr::new(p[16], p[17], p[18], p[19]));
            // A fragment with an offset holds no transport header.
            let first_piece = u16_at(p, 6)? & 0x1fff == 0;
            (src, dst, p[9], u32::from(u16_at(p, 2)?), first_piece.then_some(ihl))
        }
        ETH_IPV6 => {
            if *p.first()? >> 4 != 6 || p.len() < 40 {
                return None;
            }
            let src: [u8; 16] = p.get(8..24)?.try_into().ok()?;
            let dst: [u8; 16] = p.get(24..40)?.try_into().ok()?;
            let nh = p[6];
            // Extension headers are not walked: the next header is the protocol, and only TCP and UDP right after the header have ports.
            (IpAddr::V6(Ipv6Addr::from(src)), IpAddr::V6(Ipv6Addr::from(dst)), nh, 40 + u32::from(u16_at(p, 4)?), Some(40))
        }
        _ => return None,
    };
    let mut out = Packet { src, dst, proto, sport: 0, dport: 0, ip_len, l4: None };
    if let (6 | 17, Some(at)) = (proto, l4) {
        if let (Some(s), Some(d)) = (u16_at(p, at), u16_at(p, at + 2)) {
            out.sport = s;
            out.dport = d;
            out.l4 = Some(at);
        }
    }
    Some(out)
}

/// The DNS message of a UDP packet to port 53, as far as it was captured.
pub fn dns_message<'a>(pk: &Packet, p: &'a [u8]) -> Option<&'a [u8]> {
    if pk.proto != 17 || pk.dport != 53 {
        return None;
    }
    let at = pk.l4?;
    let udp_len = usize::from(u16_at(p, at + 4)?);
    if udp_len < 8 {
        return None;
    }
    let end = at.checked_add(udp_len)?.min(p.len());
    p.get(at + 8..end)
}

fn push_label(out: &mut String, label: &[u8]) {
    if !out.is_empty() {
        out.push('.');
    }
    for &b in label {
        if out.len() >= MAX_NAME {
            return;
        }
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
            out.push(b.to_ascii_lowercase() as char);
        } else {
            out.push('\\');
            out.push(char::from(b'0' + b / 100));
            out.push(char::from(b'0' + b / 10 % 10));
            out.push(char::from(b'0' + b % 10));
        }
    }
}

/// One name at `start`: the name as written out (only `a-z 0-9 - _ . \`, cut at `MAX_NAME`) and the offset after it in the message.
pub fn name(msg: &[u8], start: usize) -> Option<(String, usize)> {
    let (mut i, mut after, mut jumps, mut wire) = (start, None, 0usize, 0usize);
    let mut out = String::new();
    loop {
        let len = *msg.get(i)?;
        match len & 0xc0 {
            0x00 => {
                let l = usize::from(len);
                wire += 1 + l;
                if wire > MAX_WIRE {
                    return None;
                }
                if l == 0 {
                    let mut shown = if out.is_empty() { ".".to_string() } else { out };
                    shown.truncate(MAX_NAME);
                    return Some((shown, after.unwrap_or(i + 1)));
                }
                push_label(&mut out, msg.get(i + 1..i + 1 + l)?);
                i += 1 + l;
            }
            0xc0 => {
                let target = usize::from(u16::from_be_bytes([len & 0x3f, *msg.get(i + 1)?]));
                // Only backwards, so no loop can form, and a bounded number of jumps on top.
                if target >= i || jumps >= MAX_JUMPS {
                    return None;
                }
                jumps += 1;
                after.get_or_insert(i + 2);
                i = target;
            }
            _ => return None,
        }
    }
}

/// The questions (name, type) of a query (QR 0, opcode 0), at most `MAX_QUESTIONS`; nothing for a reply, another opcode, or a message
/// without one whole question.
pub fn questions(msg: &[u8]) -> Vec<(String, u16)> {
    let mut out = Vec::new();
    if msg.len() < 12 || msg[2] & 0x80 != 0 || (msg[2] >> 3) & 0x0f != 0 {
        return out;
    }
    let count = usize::from(u16::from_be_bytes([msg[4], msg[5]])).min(MAX_QUESTIONS);
    let mut i = 12;
    for _ in 0..count {
        let Some((n, next)) = name(msg, i) else { break };
        let Some(t) = msg.get(next..next + 4) else { break };
        out.push((n, u16::from_be_bytes([t[0], t[1]])));
        i = next + 4;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_written_out_and_cut() {
        let mut m = vec![0u8; 12];
        m.extend_from_slice(&[3, b'W', b'w', 0x1b, 2, b'x', b'\n', 0]);
        assert_eq!(name(&m, 12), Some(("ww\\027.x\\010".to_string(), 20)));
        // 4 labels of 63 bytes is 257 on the wire: refused.
        let mut long = vec![0u8; 12];
        for _ in 0..4 {
            long.push(63);
            long.extend_from_slice(&[0xff; 63]);
        }
        long.push(0);
        assert_eq!(name(&long, 12), None);
        // 3 labels of 63 hostile bytes: allowed on the wire, cut at 253 characters when written out.
        let mut cut = vec![0u8; 12];
        for _ in 0..3 {
            cut.push(63);
            cut.extend_from_slice(&[0xff; 63]);
        }
        cut.push(0);
        let (n, _) = name(&cut, 12).unwrap();
        assert!(n.len() <= MAX_NAME && n.starts_with("\\255"), "{n}");
    }

    #[test]
    fn pointers_only_go_backwards() {
        let mut m = vec![0u8; 12];
        m.extend_from_slice(&[0xc0, 12]);
        assert_eq!(name(&m, 12), None, "a pointer to itself");
        let mut f = vec![0u8; 12];
        f.extend_from_slice(&[0xc0, 20, 0, 0, 0, 0, 0, 0, 1, b'a', 0]);
        assert_eq!(name(&f, 12), None, "a forward pointer");
        let mut b = vec![0u8; 12];
        b.extend_from_slice(&[1, b'a', 0, 1, b'b', 0xc0, 12]);
        assert_eq!(name(&b, 15), Some(("b.a".to_string(), 19)));
        assert_eq!(name(&[0x40, 0], 0), None, "label type 0x40");
    }
}
