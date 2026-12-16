//! The one packet socket of KAgent (priv-ops.md section 9.1, network-guard.md S-28): opened by the helper as root on one interface,
//! never promiscuous, then root is dropped before the first frame is read. Only `RealSystem::open_capture` calls this; tests use fakes.

use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::Duration;

use crate::capture::{Dir, Frames, Got};

/// The user and group the helper becomes once the socket is open (`nobody`, `nogroup`).
const NOBODY: libc::uid_t = 65534;

pub struct PacketSocket {
    fd: OwnedFd,
}

fn last_error(what: &str) -> String {
    format!("{what}: {}", std::io::Error::last_os_error())
}

/// Open and bind the socket on `iface`, then drop root. Any failure closes the socket (the `OwnedFd` is dropped).
pub fn open(iface: &str) -> Result<PacketSocket, String> {
    let name = CString::new(iface).map_err(|_| "bad interface name".to_string())?;
    // SAFETY: `name` is a valid NUL-terminated string that outlives the call.
    let index = unsafe { libc::if_nametoindex(name.as_ptr()) };
    if index == 0 {
        return Err(last_error("if_nametoindex"));
    }
    // Protocol 0: the socket receives nothing until the bind names the protocol and the interface, so no frame of another interface
    // is queued in between.
    // SAFETY: plain syscall with constant arguments; the result is checked.
    let raw = unsafe { libc::socket(libc::AF_PACKET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0) };
    if raw < 0 {
        return Err(last_error("socket"));
    }
    // SAFETY: `raw` is a new, valid descriptor owned by nothing else.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    // SAFETY: an all-zero sockaddr_ll is a valid value of the C struct.
    let mut addr: libc::sockaddr_ll = unsafe { std::mem::zeroed() };
    addr.sll_family = libc::AF_PACKET as u16;
    addr.sll_protocol = (libc::ETH_P_ALL as u16).to_be();
    addr.sll_ifindex = index as i32;
    // SAFETY: `addr` is a valid sockaddr_ll and the length passed is its size.
    let bound = unsafe { libc::bind(fd.as_raw_fd(), (&addr as *const libc::sockaddr_ll).cast(), std::mem::size_of::<libc::sockaddr_ll>() as libc::socklen_t) };
    if bound < 0 {
        return Err(last_error("bind"));
    }
    // No PACKET_ADD_MEMBERSHIP: the interface is never put into promiscuous mode.
    drop_root()?;
    Ok(PacketSocket { fd })
}

/// Become `nobody` for the rest of the run (fail closed). Not root (a test): nothing to drop.
fn drop_root() -> Result<(), String> {
    // SAFETY: the id calls have no preconditions.
    if unsafe { libc::geteuid() } != 0 && unsafe { libc::getuid() } != 0 {
        return Ok(());
    }
    // SAFETY: plain syscalls with constant arguments; each result is checked.
    unsafe {
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1 as libc::c_ulong, 0 as libc::c_ulong, 0 as libc::c_ulong, 0 as libc::c_ulong) != 0 {
            return Err(last_error("prctl(PR_SET_NO_NEW_PRIVS)"));
        }
        if libc::setgroups(0, std::ptr::null()) != 0 {
            return Err(last_error("setgroups"));
        }
        if libc::setgid(NOBODY) != 0 {
            return Err(last_error("setgid"));
        }
        if libc::setuid(NOBODY) != 0 {
            return Err(last_error("setuid"));
        }
        let back = libc::setuid(0) == 0;
        if back || libc::getuid() != NOBODY || libc::geteuid() != NOBODY || libc::getgid() != NOBODY || libc::getegid() != NOBODY {
            return Err("root could not be dropped: the capture does not run".into());
        }
    }
    // No capability may be left in any set (the kernel clears them on the change of uid unless something kept them).
    let status = std::fs::read_to_string("/proc/self/status").map_err(|e| format!("cannot read /proc/self/status to check the capabilities: {e}"))?;
    caps_clear(&status)
}

/// The capability sets of `/proc/self/status` a process holds (the bounding set only limits what could be gained, so it is not one).
const CAP_SETS: [&str; 4] = ["CapInh", "CapPrm", "CapEff", "CapAmb"];

/// Every one of the four sets is listed and empty; anything else fails closed.
pub fn caps_clear(status: &str) -> Result<(), String> {
    for set in CAP_SETS {
        let value = status.lines().find_map(|l| l.strip_prefix(set)?.strip_prefix(':')).map(str::trim);
        match value.map(|v| u64::from_str_radix(v, 16)) {
            Some(Ok(0)) => {}
            Some(Ok(_)) => return Err(format!("a capability is left after the drop ({set}): the capture does not run")),
            _ => return Err(format!("{set} cannot be read after the drop: the capture does not run")),
        }
    }
    Ok(())
}

impl Frames for PacketSocket {
    fn next(&mut self, buf: &mut [u8], wait: Duration) -> Got {
        let mut pfd = libc::pollfd { fd: self.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let ms = wait.as_millis().min(1000) as libc::c_int;
        // SAFETY: one valid pollfd, count 1.
        let n = unsafe { libc::poll(&mut pfd, 1, ms) };
        if n == 0 {
            return Got::Idle;
        }
        if n < 0 {
            let e = std::io::Error::last_os_error();
            return if e.kind() == std::io::ErrorKind::Interrupted { Got::Idle } else { Got::Error(format!("poll: {e}")) };
        }
        // SAFETY: an all-zero sockaddr_ll is a valid value of the C struct.
        let mut from: libc::sockaddr_ll = unsafe { std::mem::zeroed() };
        let mut len = std::mem::size_of::<libc::sockaddr_ll>() as libc::socklen_t;
        // SAFETY: `buf` is valid for `buf.len()` bytes, `from` and `len` describe a sockaddr_ll the kernel may fill.
        let got = unsafe { libc::recvfrom(self.fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), libc::MSG_DONTWAIT | libc::MSG_TRUNC, (&mut from as *mut libc::sockaddr_ll).cast(), &mut len) };
        if got < 0 {
            let e = std::io::Error::last_os_error();
            return match e.kind() {
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted => Got::Idle,
                _ => Got::Error(format!("recvfrom: {e}")),
            };
        }
        let dir = match from.sll_pkttype {
            libc::PACKET_OUTGOING => Dir::Out,
            libc::PACKET_HOST => Dir::In,
            _ => Dir::Other,
        };
        // With MSG_TRUNC the answer is the frame's real length; only what fits in the buffer was copied.
        Got::Frame { len: (got as usize).min(buf.len()), proto: u16::from_be(from.sll_protocol), dir }
    }
}

#[cfg(test)]
mod tests {
    use super::caps_clear;

    const CLEAN: &str = "Name:\tkagent-priv\nUid:\t65534\t65534\t65534\t65534\nCapInh:\t0000000000000000\nCapPrm:\t0000000000000000\nCapEff:\t0000000000000000\nCapBnd:\t000001ffffffffff\nCapAmb:\t0000000000000000\n";

    #[test]
    fn no_capability_may_be_left_in_any_set() {
        assert_eq!(caps_clear(CLEAN), Ok(()), "the bounding set is not a held capability");
        for set in ["CapInh", "CapPrm", "CapEff", "CapAmb"] {
            let left = CLEAN.replace(&format!("{set}:\t0000000000000000"), &format!("{set}:\t0000000000002000"));
            assert!(caps_clear(&left).unwrap_err().contains(set), "{set} with CAP_NET_RAW left");
            let missing: String = CLEAN.lines().filter(|l| !l.starts_with(set)).map(|l| format!("{l}\n")).collect();
            assert!(caps_clear(&missing).is_err(), "{set} missing fails closed");
            let garbled = CLEAN.replace(&format!("{set}:\t0000000000000000"), &format!("{set}:\tzz"));
            assert!(caps_clear(&garbled).is_err(), "{set} unreadable fails closed");
        }
        assert!(caps_clear("").is_err());
    }
}
