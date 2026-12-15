//! Which program owns a connection of THIS PC (network-guard.md F22): the kernel's socket tables (`/proc/net/tcp`, `tcp6`) give the
//! local and remote address and the socket's inode, and the open files of a process (`/proc/<pid>/fd`) say which process holds
//! that inode. Files only, no helper program. A process of another user is not readable without root and is not named (the answer
//! says "not visible"); nothing here needs privilege. The platform layer (`kagent_core::platform`) has no socket reader: the `ss`
//! calls of the system tools are text for a model, not data.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;

/// Processes and descriptors looked at at most (a bounded scan).
const MAX_PROCS: usize = 4000;
const MAX_FDS: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    pub pid: u32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Socket {
    pub local: SocketAddr,
    pub remote: SocketAddr,
    pub inode: u64,
}

fn addr4(h: &str) -> Option<IpAddr> {
    Some(IpAddr::V4(Ipv4Addr::from(u32::from_str_radix(h, 16).ok()?.swap_bytes())))
}

fn addr6(h: &str) -> Option<IpAddr> {
    if h.len() != 32 {
        return None;
    }
    let mut b = [0u8; 16];
    for w in 0..4 {
        let word = u32::from_str_radix(&h[w * 8..w * 8 + 8], 16).ok()?.swap_bytes();
        b[w * 4..w * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    let v6 = Ipv6Addr::from(b);
    Some(v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(IpAddr::V6(v6)))
}

fn sock(s: &str) -> Option<SocketAddr> {
    let (a, p) = s.split_once(':')?;
    let ip = if a.len() == 8 { addr4(a)? } else { addr6(a)? };
    Some(SocketAddr::new(ip, u16::from_str_radix(p, 16).ok()?))
}

/// The established sockets of one `/proc/net/tcp` or `tcp6` text (state `01`).
pub fn parse_table(text: &str) -> Vec<Socket> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() > 9 && f[3] == "01").then(|| Some(Socket { local: sock(f[1])?, remote: sock(f[2])?, inode: f[9].parse().ok()? })).flatten()
        })
        .collect()
}

/// The owner of each inode in `wanted`, from `<root>/<pid>/fd`.
pub fn owners(root: &Path, wanted: &HashSet<u64>) -> HashMap<u64, Owner> {
    let mut out = HashMap::new();
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten().take(MAX_PROCS) {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        for fd in std::fs::read_dir(entry.path().join("fd")).into_iter().flatten().flatten().take(MAX_FDS) {
            let Ok(link) = std::fs::read_link(fd.path()) else { continue };
            let inode = link.to_str().and_then(|l| l.strip_prefix("socket:[")).and_then(|l| l.strip_suffix(']')).and_then(|l| l.parse::<u64>().ok());
            if let Some(i) = inode.filter(|i| wanted.contains(i)) {
                let name = std::fs::read_to_string(entry.path().join("comm")).unwrap_or_default();
                out.entry(i).or_insert(Owner { pid, name: super::clean::line(name.trim(), super::clean::HOST) });
            }
        }
    }
    out
}

/// This PC's established connections with their owner: `(local address, remote address) -> owner`, for those whose process is
/// visible. `root` is `/proc` (a test folder in tests).
pub fn attribute(root: &Path) -> HashMap<(SocketAddr, SocketAddr), Owner> {
    let mut socks = Vec::new();
    for t in ["net/tcp", "net/tcp6"] {
        socks.extend(parse_table(&std::fs::read_to_string(root.join(t)).unwrap_or_default()));
    }
    let wanted: HashSet<u64> = socks.iter().map(|s| s.inode).collect();
    let own = owners(root, &wanted);
    socks.into_iter().filter_map(|s| own.get(&s.inode).cloned().map(|o| ((s.local, s.remote), o))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From documentation (proc(5)), not recorded: the header and rows of `/proc/net/tcp` and `tcp6`. 0100007F is 127.0.0.1 and
    /// 0A00A8C0 is 192.168.0.10 and 097100CB is 203.0.113.9 (little-endian words); ports are hex, big-endian.
    const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:0035 00000000:0000 0A 00000000:00000000 00:00000000 00000000   101        0 111 1 0000000000000000 100 0 0 10 0\n   1: 0A00A8C0:C350 097100CB:01BB 01 00000000:00000000 02:000A7214 00000000  1000        0 4242 2 0000000000000000 20 4 30 10 -1\n";
    const TCP6: &str = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0000000000000000FFFF00000A00A8C0:C351 0000000000000000FFFF0000097100CB:0050 01 00000000:00000000 00:00000000 00000000  1000        0 4343 1 0000000000000000 20 4 30 10 -1\n   1: B80D0120000000000000000001000000:C352 B80D01200000000000000000FA000000:01BB 01 00000000:00000000 00:00000000 00000000  1000        0 4444 1 0000000000000000 20 4 30 10 -1\n";

    #[test]
    fn the_tables_are_read_established_only_and_v4_mapped_is_v4() {
        let a = parse_table(TCP);
        assert_eq!(a, vec![Socket { local: "192.168.0.10:50000".parse().unwrap(), remote: "203.0.113.9:443".parse().unwrap(), inode: 4242 }], "the listening row (state 0A) is not a connection");
        let b = parse_table(TCP6);
        assert_eq!(b.len(), 2);
        assert_eq!((b[0].local, b[0].remote), ("192.168.0.10:50001".parse().unwrap(), "203.0.113.9:80".parse().unwrap()), "an IPv4-mapped address is IPv4");
        assert_eq!((b[1].local, b[1].remote), ("[2001:db8::1]:50002".parse().unwrap(), "[2001:db8::fa]:443".parse().unwrap()));
        assert!(parse_table("garbage\nmore garbage").is_empty());
    }

    #[test]
    fn the_owner_comes_from_the_open_files_and_an_unreadable_process_is_skipped() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        std::fs::create_dir_all(root.join("net")).unwrap();
        std::fs::write(root.join("net/tcp"), TCP).unwrap();
        std::fs::write(root.join("net/tcp6"), TCP6).unwrap();
        std::fs::create_dir_all(root.join("777/fd")).unwrap();
        std::os::unix::fs::symlink("socket:[4242]", root.join("777/fd/5")).unwrap();
        std::os::unix::fs::symlink("/dev/null", root.join("777/fd/6")).unwrap();
        std::fs::write(root.join("777/comm"), "curl\n").unwrap();
        std::fs::create_dir_all(root.join("888")).unwrap(); // no fd folder: another user's process
        std::fs::create_dir_all(root.join("self")).unwrap(); // not a pid
        let got = attribute(root);
        assert_eq!(got.len(), 1, "only the socket with a visible owner: {got:?}");
        let (_, owner) = got.iter().next().unwrap();
        assert_eq!(owner, &Owner { pid: 777, name: "curl".into() });
    }
}
