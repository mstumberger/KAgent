//! `net_capture` (priv-ops.md section 9): this PC's own DNS questions or connections for 1 to 30 seconds, metadata only. The helper
//! validates every field itself, reads frames from the `System`'s packet source until its own time is up, keeps at most `MAX_RECORDS`
//! records, and never returns a byte of payload.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::frames;
use crate::ops::{fail, Fail, Response};
use crate::system::System;

pub const MAX_SECONDS: u64 = 30;
pub const MAX_RECORDS: usize = 5000;
/// The one buffer frames are read into: headers and a DNS question fit, the rest of a frame is cut by the kernel (`MSG_TRUNC`).
pub const SNAP: usize = 2048;
/// The longest wait for one frame: the end is checked at least this often.
pub const STEP: Duration = Duration::from_millis(200);
const MAX_ERRORS: u32 = 50;

/// Who the frame is for, as the kernel marks it (`sll_pkttype`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    /// Sent by this host (`PACKET_OUTGOING`).
    Out,
    /// To this host (`PACKET_HOST`).
    In,
    /// Broadcast, multicast, another host's: never parsed.
    Other,
}

/// One read of the packet source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Got {
    /// `len` bytes of the frame are in the buffer; the network-layer protocol (ethertype) and the direction.
    Frame { len: usize, proto: u16, dir: Dir },
    /// Nothing within the wait.
    Idle,
    Error(String),
}

/// An open packet socket on one interface (or a test's frames).
pub trait Frames {
    /// Wait at most `wait` for one frame and copy it into `buf`.
    fn next(&mut self, buf: &mut [u8], wait: Duration) -> Got;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Dns,
    Conns,
}

fn iface_ok(name: &str) -> bool {
    (1..=15).contains(&name.len()) && name != "." && name != ".." && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-')
}

/// The checks of priv-ops.md section 9, before anything is opened.
pub(crate) fn validate(sys: &dyn System, iface: &str, seconds: u64, kind: &str) -> Result<Kind, Fail> {
    let kind = match kind {
        "dns" => Kind::Dns,
        "conns" => Kind::Conns,
        _ => return fail("invalid_input", "kind must be dns or conns"),
    };
    if !(1..=MAX_SECONDS).contains(&seconds) {
        return fail("invalid_input", "seconds must be 1-30");
    }
    if !iface_ok(iface) {
        return fail("invalid_input", "bad interface name");
    }
    let Some(names) = sys.net_ifaces() else { return fail("failed", "cannot list /sys/class/net") };
    // Compared with each name the kernel lists: exactly one of them, never a path built from the request.
    if !names.iter().any(|n| n == iface) {
        return fail("invalid_input", format!("no interface named {iface}"));
    }
    Ok(kind)
}

#[derive(Default)]
struct Conn {
    bytes_out: u64,
    bytes_in: u64,
    packets_out: u64,
    packets_in: u64,
}

/// The records being collected: at most `MAX_RECORDS` keys, the rest counted.
#[derive(Default)]
pub struct Tally {
    dns: HashMap<(String, u16, IpAddr), u64>,
    conns: HashMap<(u8, IpAddr, u16, IpAddr, u16), Conn>,
    pub frames: u64,
    pub skipped: u64,
    pub dropped: u64,
    /// A loopback interface: the kernel hands every frame over twice (outgoing, then for the host) and both ends are this PC.
    pub loopback: bool,
}

impl Tally {
    fn len(&self) -> usize {
        self.dns.len() + self.conns.len()
    }

    /// One frame of this PC's own traffic.
    pub fn add(&mut self, kind: Kind, proto: u16, dir: Dir, bytes: &[u8]) {
        if self.loopback && dir == Dir::In {
            // The second copy of a frame already counted as outgoing.
            return;
        }
        self.frames += 1;
        if dir == Dir::Other {
            self.skipped += 1;
            return;
        }
        let Some(pk) = frames::packet(proto, bytes) else { return };
        match kind {
            Kind::Dns => {
                // Only questions this PC sends: a PC that answers DNS for others (libvirt, a hotspot) receives theirs.
                if dir != Dir::Out {
                    return;
                }
                let Some(msg) = frames::dns_message(&pk, bytes) else { return };
                for (name, qtype) in frames::questions(msg) {
                    let full = self.len() >= MAX_RECORDS;
                    match self.dns.get_mut(&(name.clone(), qtype, pk.dst)) {
                        Some(c) => *c += 1,
                        None if full => self.dropped += 1,
                        None => {
                            self.dns.insert((name, qtype, pk.dst), 1);
                        }
                    }
                }
            }
            Kind::Conns => {
                let (from, to) = ((pk.src, pk.sport), (pk.dst, pk.dport));
                // On loopback both ends are this PC: the lower end is "local", so a flow shows once whichever end sent the frame.
                let out = if self.loopback { from <= to } else { dir == Dir::Out };
                let ((l, lp), (r, rp)) = if out { (from, to) } else { (to, from) };
                let key = (pk.proto, l, lp, r, rp);
                let full = self.len() >= MAX_RECORDS;
                let c = match self.conns.get_mut(&key) {
                    Some(c) => c,
                    None if full => {
                        self.dropped += 1;
                        return;
                    }
                    None => self.conns.entry(key).or_default(),
                };
                let n = u64::from(pk.ip_len);
                if out {
                    c.bytes_out = c.bytes_out.saturating_add(n);
                    c.packets_out += 1;
                } else {
                    c.bytes_in = c.bytes_in.saturating_add(n);
                    c.packets_in += 1;
                }
            }
        }
    }

    /// The records of the answer: only these fields, never a byte of a frame.
    pub fn records(&self) -> Vec<Value> {
        let mut dns: Vec<_> = self.dns.iter().collect();
        dns.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
        let mut conns: Vec<_> = self.conns.iter().collect();
        conns.sort_by(|a, b| (b.1.packets_out + b.1.packets_in).cmp(&(a.1.packets_out + a.1.packets_in)).then_with(|| a.0.cmp(b.0)));
        dns.into_iter()
            .map(|((name, qtype, server), count)| json!({"name": name, "qtype": qtype, "server": server.to_string(), "count": count}))
            .chain(conns.into_iter().map(|((proto, l, lp, r, rp), c)| {
                json!({"proto": proto, "local": l.to_string(), "localPort": lp, "remote": r.to_string(), "remotePort": rp,
                       "bytesOut": c.bytes_out, "bytesIn": c.bytes_in, "packetsOut": c.packets_out, "packetsIn": c.packets_in})
            }))
            .collect()
    }
}

/// Read `frames` until `seconds` have passed on the helper's own clock. Ends also when frames never stop coming and when none come.
pub fn collect(src: &mut dyn Frames, kind: Kind, seconds: u64, loopback: bool) -> (Tally, Option<String>) {
    let end = Instant::now() + Duration::from_secs(seconds);
    let mut buf = vec![0u8; SNAP];
    let mut tally = Tally { loopback, ..Tally::default() };
    let (mut errors, mut last_error) = (0u32, None);
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match src.next(&mut buf, left.min(STEP)) {
            Got::Frame { len, proto, dir } => tally.add(kind, proto, dir, &buf[..len.min(SNAP)]),
            Got::Idle => {}
            Got::Error(e) => {
                errors += 1;
                last_error = Some(e);
                if errors >= MAX_ERRORS {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10).min(left));
            }
        }
    }
    buf.fill(0);
    (tally, last_error)
}

/// The op: validate, open, read, answer.
pub(crate) fn run(sys: &mut dyn System, iface: &str, seconds: u64, kind: &str, dry: bool, r: &mut Response) -> Result<(), Fail> {
    let k = validate(sys, iface, seconds, kind)?;
    if dry {
        r.ok = true;
        return Ok(());
    }
    // Read before the socket is opened: after it the helper is `nobody`.
    let loopback = sys.read(&Path::new("/sys/class/net").join(iface).join("type")).is_some_and(|t| t.trim() == ARPHRD_LOOPBACK);
    let forwards = forwards(sys.read(Path::new(V4_FORWARD)), sys.read(Path::new(V6_FORWARD)));
    // A last stop of the whole process if anything below hangs: the capture always ends.
    sys.alarm(seconds + 5);
    let mut src = match sys.open_capture(iface) {
        Ok(s) => s,
        Err(e) => return fail("failed", e),
    };
    let (tally, error) = collect(src.as_mut(), k, seconds, loopback);
    drop(src);
    r.ok = true;
    r.message = error.map(|e| format!("the capture ended early after repeated read errors: {e}"));
    r.capture = Some(json!({
        "kind": kind, "iface": iface, "seconds": seconds, "forwards": forwards, "frames": tally.frames, "skipped": tally.skipped, "dropped": tally.dropped,
        "records": tally.records(),
    }));
    Ok(())
}

/// The type `/sys/class/net/<iface>/type` gives a loopback interface (`ARPHRD_LOOPBACK`).
const ARPHRD_LOOPBACK: &str = "772";
pub const V4_FORWARD: &str = "/proc/sys/net/ipv4/ip_forward";
pub const V6_FORWARD: &str = "/proc/sys/net/ipv6/conf/all/forwarding";

/// Whether this PC forwards packets for others (Docker, libvirt, a hotspot), so the capture also sees what it forwards: true when
/// either switch is on, false when both are read and off, `None` when that is not known.
pub fn forwards(v4: Option<String>, v6: Option<String>) -> Option<bool> {
    let on = |v: &Option<String>| v.as_deref().map(|t| t.trim() != "0");
    match (on(&v4), on(&v6)) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (Some(false), Some(false)) => Some(false),
        _ => None,
    }
}

/// The names `/sys/class/net` lists.
pub fn list_ifaces(dir: &Path) -> Option<Vec<String>> {
    let rd = std::fs::read_dir(dir).ok()?;
    Some(rd.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect())
}
