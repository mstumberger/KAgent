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
