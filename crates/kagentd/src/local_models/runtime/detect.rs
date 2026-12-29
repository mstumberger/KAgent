//! What the setup needs to know about this machine (local-models.md section 13F.3), read only: the NVIDIA driver, the Vulkan loader,
//! the architecture, `tar`, and the llama-servers that are not KAgent's (the owner's own router) with their ports and units. Nothing here
//! sends a request to a server, stops one or edits a unit. Every text read (`/proc`, unit files, program output) is data: only the
//! fields below are taken from it, checked, and cut.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use kagent_core::platform::gpu::{self, Gpu, NvidiaDriver};
use serde::Serialize;

use crate::local_models::router_trust::is_our_router;

/// The machine as the choice of section 13F.4 sees it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    pub arch: String,
    pub nvidia: Option<NvidiaDriver>,
    /// An NVIDIA card, from `nvidia-smi` or sysfs (vendor 0x10de).
    pub nvidia_card: bool,
    pub amd_card: bool,
    pub vulkan_loader: bool,
    pub tar: bool,
    /// The version of the system's glibc; `None` when it did not say.
    pub glibc: Option<(u32, u32)>,
}

/// The library folders looked at when `ldconfig` does not answer.
const LIB_DIRS: [&str; 5] = ["/usr/lib/x86_64-linux-gnu", "/usr/lib64", "/usr/lib", "/lib/x86_64-linux-gnu", "/lib64"];

/// Whether the text of `ldconfig -p` lists the Vulkan loader.
pub fn ldconfig_has_vulkan(out: &str) -> bool {
    out.lines().any(|l| l.trim_start().starts_with("libvulkan.so.1 "))
}

async fn vulkan_loader() -> bool {
    if let kagent_core::platform::trusted::Found::Trusted(ldconfig) = kagent_core::platform::trusted::find("ldconfig") {
        let run = kagent_core::footprint::tokio_command(&ldconfig).arg("-p").env_clear().kill_on_drop(true).output();
        if let Ok(Ok(o)) = tokio::time::timeout(Duration::from_secs(5), run).await {
            if ldconfig_has_vulkan(&String::from_utf8_lossy(&o.stdout[..o.stdout.len().min(4 * 1024 * 1024)])) {
                return true;
            }
        }
    }
    LIB_DIRS.iter().any(|d| std::fs::symlink_metadata(Path::new(d).join("libvulkan.so.1")).is_ok())
}

/// `glibc 2.35` (`getconf GNU_LIBC_VERSION`) -> (2, 35).
pub fn parse_glibc(out: &str) -> Option<(u32, u32)> {
    let mut parts = out.trim().strip_prefix("glibc ")?.split('.');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

async fn glibc() -> Option<(u32, u32)> {
    let kagent_core::platform::trusted::Found::Trusted(getconf) = kagent_core::platform::trusted::find("getconf") else { return None };
    let run = kagent_core::footprint::tokio_command(&getconf).arg("GNU_LIBC_VERSION").env_clear().kill_on_drop(true).output();
    let out = tokio::time::timeout(Duration::from_secs(5), run).await.ok()?.ok()?;
    parse_glibc(&String::from_utf8_lossy(&out.stdout[..out.stdout.len().min(200)]))
}

impl Facts {
    /// This machine now; `gpus` are the cards of section 8.
    pub async fn probe(gpus: &[Gpu]) -> Facts {
        let drm = tokio::task::spawn_blocking(|| gpu::read_drm(Path::new("/sys/class/drm"))).await.unwrap_or_default();
        let (nvidia, vulkan_loader, glibc) = tokio::join!(gpu::probe_nvidia_driver(), vulkan_loader(), glibc());
        Facts {
            arch: std::env::consts::ARCH.to_string(),
            nvidia,
            nvidia_card: gpus.iter().any(|g| g.source == "nvidia-smi") || gpu::has_vendor(&drm, "0x10de"),
            amd_card: gpus.iter().any(|g| g.source == "sysfs") || gpu::has_vendor(&drm, "0x1002"),
            vulkan_loader,
            tar: matches!(kagent_core::platform::trusted::find("tar"), kagent_core::platform::trusted::Found::Trusted(_)),
            glibc,
        }
    }
}

/// A llama-server that is not KAgent's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Foreign {
    pub pid: u32,
    /// argv[0], at most 200 characters, scrubbed.
    pub program: String,
    pub ports: Vec<u16>,
    /// Where it answers on this machine, `http://<address>:<port>/v1`, from its first listening socket (section 13.1a).
    pub url: Option<String>,
    /// Started without a model argument: a router.
    pub router: bool,
    /// Its arguments name an API key (the value is never kept).
    pub wants_key: bool,
    pub unit: Option<String>,
    /// `user` or `system` with a unit.
    pub scope: Option<&'static str>,
    /// Its own llama-server processes (a router's models).
    pub children: usize,
    /// The command the owner runs to stop it, as text.
    pub stop: String,
}

/// A unit file that starts a llama-server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnitFile {
    pub unit: String,
    pub scope: &'static str,
    pub running: bool,
}

/// `20.2 GB` for a number of MiB, as text for a sentence.
pub fn gb(mb: u64) -> String {
    format!("{:.1} GB", mb as f64 / 1024.0)
}

/// What may be shown of a text read from the machine: one line, at most `max` characters, secrets scrubbed.
pub fn shown(text: &str, max: usize) -> String {
    let line: String = text.chars().filter(|c| !c.is_control()).take(max).collect();
    kagent_core::secrets::scrub(&line)
}

/// Whether `name` is a unit name a command may carry.
pub fn plain_unit(name: &str) -> bool {
    !name.is_empty() && name.len() <= 255 && name.chars().all(|c| c.is_ascii_alphanumeric() || ":_.@-".contains(c)) && !name.starts_with('-')
}

/// The unit of a process from the text of `/proc/<pid>/cgroup`: the last `*.service` of its path that is not the user manager itself,
/// with `user` when it is under a user manager.
pub fn unit_of(cgroup: &str) -> Option<(String, &'static str)> {
    let path = cgroup.lines().find_map(|l| l.strip_prefix("0::")).or_else(|| cgroup.lines().find_map(|l| l.splitn(3, ':').nth(2)))?;
    let unit = path.split('/').rfind(|p| p.ends_with(".service") && !p.starts_with("user@"))?;
    Some((unit.to_string(), if path.contains("/user@") { "user" } else { "system" }))
}

/// The stop command for a server with `unit` (or none) as text; a unit with an unusual name gets none.
pub fn stop_command(pid: u32, unit: Option<&(String, &'static str)>) -> String {
    match unit {
        Some((u, "user")) if plain_unit(u) => format!("systemctl --user stop {u}; to keep it off: systemctl --user disable {u}"),
        Some((u, _)) if plain_unit(u) => format!("sudo systemctl stop {u}; to keep it off: sudo systemctl disable {u}"),
        Some(_) => "it runs from a unit with an unusual name: stop it yourself".into(),
        None => format!("kill {pid}"),
    }
}

/// The address of `/proc/net/tcp` (8 digits) or `tcp6` (32 digits): 32-bit words printed in the machine's byte order.
fn address(hex: &str) -> Option<IpAddr> {
    let word = |i: usize| Some(u32::from_str_radix(hex.get(i * 8..i * 8 + 8)?, 16).ok()?.to_ne_bytes());
    match hex.len() {
        8 => Some(IpAddr::V4(Ipv4Addr::from(word(0)?))),
        32 => {
            let bytes: Vec<u8> = [word(0)?, word(1)?, word(2)?, word(3)?].concat();
            Some(IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?)).to_canonical())
        }
        _ => None,
    }
}

/// The base URL of a server that listens on `at`: a socket on every address is reached through the loopback one.
pub(super) fn url_of(at: SocketAddr) -> String {
    let ip = match at.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    format!("http://{}/v1", SocketAddr::new(ip, at.port()))
}

/// Whether the arguments carry one of `names`, as `--name value` or `--name=value`. Only the names are looked at.
pub(super) fn has_flag(cmdline: &[u8], names: &[&str]) -> bool {
    cmdline.split(|b| *b == 0).skip(1).any(|a| names.iter().any(|n| a.strip_prefix(n.as_bytes()).is_some_and(|rest| rest.is_empty() || rest[0] == b'=')))
}

const MODEL_FLAGS: [&str; 9] = ["-m", "--model", "-mu", "--model-url", "-hf", "-hfr", "--hf-repo", "-dr", "--docker-repo"];
const KEY_FLAGS: [&str; 2] = ["--api-key", "--api-key-file"];

/// The listening TCP sockets of `/proc/net/tcp` or `tcp6` text, by socket inode.
pub fn listening(tcp: &str) -> HashMap<u64, SocketAddr> {
    tcp.lines()
        .skip(1)
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() <= 9 || f[3] != "0A" {
                return None;
            }
            let (ip, port) = f[1].rsplit_once(':')?;
            Some((f[9].parse().ok()?, SocketAddr::new(address(ip)?, u16::from_str_radix(port, 16).ok()?)))
        })
        .collect()
}

pub(super) struct Proc {
    ppid: u32,
    pub(super) cmdline: Vec<u8>,
    argv0: String,
}

pub(super) fn read_proc(root: &Path) -> HashMap<u32, Proc> {
    let mut out = HashMap::new();
    for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let Ok(mut cmdline) = std::fs::read(e.path().join("cmdline")) else { continue };
        cmdline.truncate(64 * 1024);
        let argv0 = String::from_utf8_lossy(cmdline.split(|b| *b == 0).next().unwrap_or_default()).into_owned();
        let stat = std::fs::read_to_string(e.path().join("stat")).unwrap_or_default();
        let ppid = stat.rfind(')').and_then(|i| stat[i + 1..].split_whitespace().nth(1)).and_then(|s| s.parse().ok()).unwrap_or(0);
        out.insert(pid, Proc { ppid, cmdline, argv0 });
    }
    out
}

fn is_llama(p: &Proc) -> bool {
    Path::new(&p.argv0).file_name().is_some_and(|n| n == "llama-server")
}

/// The `socket:[inode]` links of `<root>/<pid>/fd`.
pub(super) fn sockets(root: &Path, pid: u32) -> Vec<u64> {
    std::fs::read_dir(root.join(pid.to_string()).join("fd"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|fd| std::fs::read_link(fd.path()).ok())
        .filter_map(|t| t.to_str().and_then(|s| s.strip_prefix("socket:[")).and_then(|s| s.strip_suffix(']')).and_then(|s| s.parse().ok()))
        .collect()
}

/// Every llama-server under `root` (`/proc`) that is not KAgent's router (its arguments carry `presets`) or below it; a foreign
/// router's model processes are folded into it.
pub fn foreign_servers(root: &Path, presets: &Path) -> Vec<Foreign> {
    let procs = read_proc(root);
    let ours = |pid: u32| procs.get(&pid).is_some_and(|p| is_llama(p) && is_our_router(&p.cmdline, presets));
    // The pid itself and its ancestors, nearest first (a loop in made-up data ends after 64 steps).
    let line = |pid: u32| {
        let mut out = vec![pid];
        while let Some(p) = procs.get(out.last().unwrap()) {
            if p.ppid <= 1 || out.len() > 64 || out.contains(&p.ppid) {
                break;
            }
            out.push(p.ppid);
        }
        out
    };
    let mut at = HashMap::new();
    for f in ["net/tcp", "net/tcp6"] {
        at.extend(listening(&std::fs::read_to_string(root.join(f)).unwrap_or_default()));
    }
    let mut roots: Vec<Foreign> = Vec::new();
    let mut children: HashMap<u32, usize> = HashMap::new();
    let mut pids: Vec<u32> = procs.iter().filter(|(_, p)| is_llama(p)).map(|(pid, _)| *pid).collect();
    pids.sort_unstable();
    for pid in pids {
        let chain = line(pid);
        if chain.iter().any(|a| ours(*a)) {
            continue;
        }
        // The topmost llama-server above it is the server it belongs to.
        if let Some(top) = chain.iter().skip(1).rfind(|a| procs.get(a).is_some_and(is_llama)) {
            *children.entry(*top).or_default() += 1;
            continue;
        }
        let unit = unit_of(&std::fs::read_to_string(root.join(pid.to_string()).join("cgroup")).unwrap_or_default());
        let mut own: Vec<SocketAddr> = sockets(root, pid).iter().filter_map(|i| at.get(i).copied()).collect();
        own.sort_unstable_by_key(|a| (a.port(), a.ip()));
        let mut ports: Vec<u16> = own.iter().map(|a| a.port()).collect();
        ports.dedup();
        let cmdline = &procs[&pid].cmdline;
        roots.push(Foreign {
            pid,
            program: shown(&procs[&pid].argv0, 200),
            ports,
            url: own.first().map(|a| url_of(*a)),
            router: !has_flag(cmdline, &MODEL_FLAGS),
            wants_key: has_flag(cmdline, &KEY_FLAGS),
            stop: stop_command(pid, unit.as_ref()),
            scope: unit.as_ref().map(|(_, s)| *s),
            unit: unit.map(|(u, _)| if plain_unit(&u) { u } else { "a unit with an unusual name".into() }),
            children: 0,
        });
    }
    for f in &mut roots {
        f.children = children.get(&f.pid).copied().unwrap_or(0);
    }
    roots
}

/// Whether the text of a unit file starts a llama-server: an `ExecStart=` whose program (after its prefixes) is called `llama-server`.
pub fn starts_llama_server(text: &str) -> bool {
    text.lines().filter_map(|l| l.trim().strip_prefix("ExecStart=")).any(|cmd| {
        let program = cmd.trim_start_matches(['@', '-', ':', '+', '!']).split_whitespace().next().unwrap_or_default();
        Path::new(program).file_name().is_some_and(|n| n == "llama-server")
    })
}

/// The unit folders: the user's own and the system's, with their scope.
pub fn unit_dirs(home: Option<&str>) -> Vec<(PathBuf, &'static str)> {
    let mut out: Vec<(PathBuf, &'static str)> = home.map(|h| (Path::new(h).join(".config/systemd/user"), "user")).into_iter().collect();
    out.push((PathBuf::from("/etc/systemd/user"), "user"));
    out.push((PathBuf::from("/etc/systemd/system"), "system"));
    out
}

/// The `*.service` files in `dirs` that start a llama-server (at most 500 files, 64 KB each); `running` when one of `foreign` runs from it.
pub fn llama_units(dirs: &[(PathBuf, &'static str)], foreign: &[Foreign]) -> Vec<UnitFile> {
    let mut out = Vec::new();
    let mut seen = 0;
    for (dir, scope) in dirs {
        let mut names: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.ends_with(".service")).collect();
        names.sort();
        for name in names {
            seen += 1;
            if seen > 500 {
                return out;
            }
            let path = dir.join(&name);
            let text = match std::fs::symlink_metadata(&path) {
                Ok(m) if m.is_file() && m.len() <= 64 * 1024 => std::fs::read_to_string(&path).unwrap_or_default(),
                _ => continue,
            };
            if starts_llama_server(&text) {
                let unit = if plain_unit(&name) { name } else { "a unit with an unusual name".into() };
                let running = foreign.iter().any(|f| f.unit.as_deref() == Some(unit.as_str()) && f.scope == Some(*scope));
                out.push(UnitFile { unit, scope, running });
            }
        }
    }
    out
}
