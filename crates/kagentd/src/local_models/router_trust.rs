//! What the router's process must prove before KAgent trusts it (local-models.md sections 13.1 and 13.4): the binary is one only the
//! owner or root can change, the port answering is held by the child KAgent started, and a leftover process is exactly KAgent's router.
//! Everything is read from files (`/proc`, the file system): no unsafe code, no helper program.

use std::ffi::OsString;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The `llama-server` found, refused with the reason, or not there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Binary {
    Found(PathBuf),
    Refused { path: PathBuf, why: String },
    Missing,
}

/// `configured` (the tests' binary) or `llama-server` in the absolute entries of `path_var`, resolved to its real absolute path and
/// accepted only when the file and its folder belong to `me` or root and neither can be written by the group or others.
pub fn find_binary(configured: Option<&Path>, search: bool, path_var: Option<OsString>, me: u32) -> Binary {
    let candidate = match configured {
        Some(p) => Some(p.to_path_buf()),
        None if search => path_var.and_then(|v| std::env::split_paths(&v).filter(|d| d.is_absolute()).map(|d| d.join("llama-server")).find(|p| p.is_file())),
        None => None,
    };
    let Some(candidate) = candidate else { return Binary::Missing };
    match trusted(&candidate, me) {
        Ok(real) => Binary::Found(real),
        Err(why) => Binary::Refused { path: candidate, why },
    }
}

fn trusted(candidate: &Path, me: u32) -> Result<PathBuf, String> {
    let shown = candidate.display();
    let real = std::fs::canonicalize(candidate).map_err(|e| format!("{shown} is not used: it cannot be resolved ({e})"))?;
    let meta = std::fs::metadata(&real).map_err(|e| format!("{shown} is not used: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{shown} is not used: it is not a file"));
    }
    if let Some(why) = loose(&meta, me) {
        return Err(format!("{shown} is not used: it {why}"));
    }
    let folder = real.parent().ok_or_else(|| format!("{shown} is not used: it has no folder"))?;
    let fmeta = std::fs::metadata(folder).map_err(|e| format!("{shown} is not used: {e}"))?;
    if let Some(why) = loose(&fmeta, me) {
        return Err(format!("{shown} is not used: its folder {} {why}", folder.display()));
    }
    Ok(real)
}

/// Why a file or folder could be changed by someone other than the owner or root.
fn loose(meta: &std::fs::Metadata, me: u32) -> Option<&'static str> {
    if meta.uid() != me && meta.uid() != 0 {
        return Some("belongs to another user");
    }
    if meta.mode() & 0o022 != 0 {
        return Some("can be written by others");
    }
    None
}

/// The inode of the socket listening on 127.0.0.1:`port`, from the text of `/proc/net/tcp`.
pub fn listen_inode(tcp: &str, port: u16) -> Option<u64> {
    let want = format!("0100007F:{port:04X}");
    tcp.lines().skip(1).find_map(|line| {
        let f: Vec<&str> = line.split_whitespace().collect();
        (f.len() > 9 && f[1].eq_ignore_ascii_case(&want) && f[3] == "0A").then(|| f[9].parse().ok()).flatten()
    })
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
    let want = presets.display().to_string();
    args.windows(2).any(|w| w[0] == "--models-preset" && w[1] == want) || args.iter().any(|a| a.strip_prefix("--models-preset=") == Some(want.as_str()))
}

#[cfg(test)]
#[path = "router_trust_tests.rs"]
mod tests;
