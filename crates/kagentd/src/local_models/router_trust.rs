//! What the router's process must prove before KAgent trusts it (local-models.md section 13.4): the port answering is held by the
//! child KAgent started, and a leftover process is exactly KAgent's router. The binary's own checks are in `router_binary.rs`.
//! Everything is read from files (`/proc`, the file system): no unsafe code, no helper program.

use std::path::Path;

/// The inode of the socket listening on 127.0.0.1:`port`, from the text of `/proc/net/tcp`.
pub fn listen_inode(tcp: &str, port: u16) -> Option<u64> {
    let want = format!("{}:{port:04X}", loopback_hex(cfg!(target_endian = "big")));
    tcp.lines().skip(1).find_map(|line| {
        let f: Vec<&str> = line.split_whitespace().collect();
        (f.len() > 9 && f[1].eq_ignore_ascii_case(&want) && f[3] == "0A").then(|| f[9].parse().ok()).flatten()
    })
}

/// 127.0.0.1 as `/proc/net/tcp` prints it: the address as a number in the machine's own byte order.
pub fn loopback_hex(big_endian: bool) -> &'static str {
    if big_endian { "7F000001" } else { "0100007F" }
}

/// `pid` and every process below it, from the parent field of `<proc>/<n>/stat`.
fn family(proc_root: &Path, pid: u32) -> Vec<u32> {
    let mut parents: Vec<(u32, u32)> = Vec::new();
    for e in std::fs::read_dir(proc_root).into_iter().flatten().flatten() {
        let Some(n) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let Ok(stat) = std::fs::read_to_string(e.path().join("stat")) else { continue };
        // The name in brackets may hold spaces: the fields after its closing bracket are state, then the parent.
        let Some(rest) = stat.rfind(')').map(|i| &stat[i + 1..]) else { continue };
        if let Some(ppid) = rest.split_whitespace().nth(1).and_then(|s| s.parse().ok()) {
            parents.push((n, ppid));
        }
    }
    let mut out = vec![pid];
    let mut i = 0;
    while i < out.len() {
        let p = out[i];
        out.extend(parents.iter().filter(|(n, pp)| *pp == p && !out.contains(n)).map(|(n, _)| *n).collect::<Vec<_>>());
        i += 1;
    }
    out
}

/// Whether `pid` or one of its descendants holds the socket `inode` (a `socket:[inode]` link in `<proc>/<n>/fd`).
pub fn holds_socket(proc_root: &Path, pid: u32, inode: u64) -> bool {
    let want = format!("socket:[{inode}]");
    family(proc_root, pid).into_iter().any(|n| {
        std::fs::read_dir(proc_root.join(n.to_string()).join("fd")).into_iter().flatten().flatten().any(|fd| std::fs::read_link(fd.path()).is_ok_and(|t| t.as_os_str() == want.as_str()))
    })
}

/// The proof of section 13.4: 127.0.0.1:`port` listens and its socket is held by `pid` or a descendant. Anything unreadable is no proof.
pub fn port_is_childs(pid: u32, port: u16) -> bool {
    let Ok(tcp) = std::fs::read_to_string("/proc/net/tcp") else { return false };
    listen_inode(&tcp, port).is_some_and(|inode| pid > 1 && holds_socket(Path::new("/proc"), pid, inode))
}

/// Whether the NUL-separated `cmdline` is exactly KAgent's router: argv[0] is a `llama-server` and the arguments carry
/// `--models-preset <presets>`.
pub fn is_our_router(cmdline: &[u8], presets: &Path) -> bool {
    let args: Vec<String> = cmdline.split(|b| *b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
    let Some(first) = args.first() else { return false };
    if Path::new(first).file_name().is_none_or(|n| n != "llama-server") {
        return false;
    }
    // The same file under another spelling (a link, a doubled or trailing slash) is the same file.
    let real = std::fs::canonicalize(presets).ok();
    let same = |a: &str| Path::new(a) == presets || real.as_ref().is_some_and(|r| std::fs::canonicalize(a).is_ok_and(|x| x == *r));
    args.windows(2).any(|w| w[0] == "--models-preset" && same(&w[1])) || args.iter().any(|a| a.strip_prefix("--models-preset=").is_some_and(same))
}

#[cfg(test)]
#[path = "router_trust_tests.rs"]
mod tests;
