//! The question of a DNS query (RFC 1035 sections 4.1.1, 4.1.2 and 4.1.4; docs/specs/network-guard.md section 23.7). Every byte is
//! hostile: labels of at most 63 bytes, names of at most 255 bytes on the wire, compression pointers only backwards and at most 16 of
//! them, the label types 0x40 and 0x80 refused, at most 4 questions. A byte that is not a letter, a digit, `-` or `_` is written
//! `\DDD` (as `dig` does), so no hidden character, control or markup survives; the result is then cleaned as every network string.

use super::clean;

/// At most this many questions of one message are read.
pub const MAX_QUESTIONS: usize = 4;
const MAX_JUMPS: usize = 16;
const MAX_WIRE: usize = 255;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub name: String,
    pub qtype: u16,
}

/// The name of a type for the owner; others as `TYPE<n>` (RFC 3597).
pub fn type_name(t: u16) -> String {
    match t {
        1 => "A".into(),
        2 => "NS".into(),
        5 => "CNAME".into(),
        6 => "SOA".into(),
        12 => "PTR".into(),
        15 => "MX".into(),
        16 => "TXT".into(),
        28 => "AAAA".into(),
        33 => "SRV".into(),
        64 => "SVCB".into(),
        65 => "HTTPS".into(),
        255 => "ANY".into(),
        n => format!("TYPE{n}"),
    }
}

fn push_label(out: &mut String, label: &[u8]) {
    if !out.is_empty() {
        out.push('.');
    }
    for &b in label {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
            out.push(b.to_ascii_lowercase() as char);
        } else {
            out.push_str(&format!("\\{b:03}"));
        }
    }
}

/// One name at `start`: the name and the offset just after it in the message (after the first pointer, if any).
pub fn name(msg: &[u8], start: usize) -> Option<(String, usize)> {
    let (mut i, mut after, mut jumps, mut wire) = (start, None, 0usize, 0usize);
    let mut out = String::new();
    loop {
        let len = *msg.get(i)?;
        match len & 0xc0 {
            0x00 => {
                if len == 0 {
                    wire += 1;
                    if wire > MAX_WIRE {
                        return None;
                    }
                    let next = after.unwrap_or(i + 1);
                    let shown = if out.is_empty() { ".".to_string() } else { out };
                    return Some((clean::line(&shown, clean::DNS), next));
                }
                let l = usize::from(len);
                wire += 1 + l;
                if wire > MAX_WIRE {
                    return None;
                }
                push_label(&mut out, msg.get(i + 1..i + 1 + l)?);
                i += 1 + l;
            }
            0xc0 => {
                let target = usize::from(u16::from_be_bytes([len & 0x3f, *msg.get(i + 1)?]));
                // Only backwards, so a loop cannot form, and a bounded number of jumps on top.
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

/// The questions of a query (QR 0, opcode 0), at most `MAX_QUESTIONS`; `None` for a reply, another opcode, or a message that does
/// not hold one whole question.
pub fn questions(msg: &[u8]) -> Option<Vec<Question>> {
    if msg.len() < 12 || msg[2] & 0x80 != 0 || (msg[2] >> 3) & 0x0f != 0 {
        return None;
    }
    let count = usize::from(u16::from_be_bytes([msg[4], msg[5]])).min(MAX_QUESTIONS);
    let mut out = Vec::with_capacity(count);
    let mut i = 12;
    for _ in 0..count {
        let Some((n, next)) = name(msg, i) else { break };
        let Some(t) = msg.get(next..next + 4) else { break };
        out.push(Question { name: n, qtype: u16::from_be_bytes([t[0], t[1]]) });
        i = next + 4;
    }
    (!out.is_empty()).then_some(out)
}
