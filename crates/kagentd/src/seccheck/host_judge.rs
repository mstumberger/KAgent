//! What is found on this PC from what was read (security-checks.md section 19.7 H4; security work). A find holds cleaned names, fixed
//! variable names, a certificate's path and numbers; nothing of an environment beyond that exists to be held.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

use super::host_read::Seen;
use super::signs_rules::*;
use crate::net::guard::clean;
use crate::watch::Severity;

/// A certificate there is the system's own.
const SYSTEM_TRUST: [&str; 6] = ["/etc/ssl", "/etc/pki", "/etc/ca-certificates", "/usr/share/ca-certificates", "/usr/lib/ssl", "/usr/local/share/ca-certificates"];
/// A larger file is a bundle.
const CERT_MAX: u64 = 256 * 1024;
const BEGIN: &[u8] = b"-----BEGIN CERTIFICATE-----";
const END: &[u8] = b"-----END CERTIFICATE-----";
/// A bundle holds many more.
const CERTS_MAX: usize = 3;
/// A process name in an alert.
pub const COMM_SHOWN: usize = 15;
const PATH_SHOWN: usize = 160;
/// Program names in one find.
const PROGRAMS_SHOWN: usize = 3;

/// One thing found: what an alert is made of. `what` is the end of its key and holds no process id.
pub struct Find {
    pub rule: &'static str,
    pub severity: Severity,
    pub what: String,
    /// What was read: the same again is no new occurrence.
    pub state: String,
    pub evidence: Vec<String>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A path with `..` is under no folder: it can leave the one it begins with.
pub fn system_trust(path: &Path) -> bool {
    !path.components().any(|c| c == Component::ParentDir)
        && (SYSTEM_TRUST.iter().any(|folder| path.starts_with(folder)) || path.components().any(|c| c.as_os_str() == "certifi"))
}

/// Where `needle` first stands in `bytes`.
fn position(bytes: &[u8], needle: &[u8]) -> Option<usize> {
    bytes.windows(needle.len()).position(|w| w == needle)
}

/// The hash of the certificate blocks of a file that holds 1 to 3 of them: what stands around them may be anything, also a secret, and
/// is not hashed. The last component is not followed and only a regular file is read; `O_NONBLOCK` keeps a pipe of that name from
/// holding the pass.
fn certificate(path: &Path) -> Option<String> {
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(CERT_MAX + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > CERT_MAX {
        return None;
    }
    let (mut rest, mut held, mut blocks) = (bytes.as_slice(), 0, Sha256::new());
    while let Some(at) = position(rest, BEGIN) {
        held += 1;
        rest = &rest[at + BEGIN.len()..];
        if let Some(end) = position(rest, END) {
            blocks.update(&rest[..end]);
            rest = &rest[end..];
        }
    }
    (1..=CERTS_MAX).contains(&held).then(|| hex(&blocks.finalize()))
}

/// The ATT&CK line of a rule.
pub fn attack_line(rule: &str) -> String {
    let names: Vec<String> = rule_of(rule).attack.iter().filter_map(|id| ATTACK.iter().find(|a| a.0 == *id).map(|a| format!("{} {}", a.0, a.1))).collect();
    format!("ATT&CK (our mapping): {}", names.join(", "))
}

/// The processes that trust one certificate file.
#[derive(Default)]
struct Trusting {
    /// Of a process with a proxy variable, when there is one.
    pid: u32,
    content: String,
    pids: BTreeSet<u32>,
    programs: BTreeSet<String>,
    variables: BTreeSet<&'static str>,
    proxies: BTreeSet<&'static str>,
}

/// `host-proxy-ca`: one find per certificate file, whatever the programs that use it are called.
pub fn proxy_ca(seen: &Seen, trusted: &[String]) -> Vec<Find> {
    let mut read: HashMap<PathBuf, Option<String>> = HashMap::new();
    let mut by: BTreeMap<PathBuf, Trusting> = BTreeMap::new();
    for process in &seen.processes {
        let Some(env) = &process.env else { continue };
        if trusted.contains(&process.comm) {
            continue;
        }
        for (variable, path) in &env.certs {
            if !path.is_absolute() || system_trust(path) {
                continue;
            }
            let Some(content) = read.entry(path.clone()).or_insert_with(|| certificate(path)).clone() else { continue };
            let group = by.entry(path.clone()).or_default();
            if group.pids.is_empty() || (group.proxies.is_empty() && !env.proxies.is_empty()) {
                group.pid = process.pid;
            }
            group.content = content;
            group.pids.insert(process.pid);
            group.programs.insert(clean::line(&process.comm, COMM_SHOWN));
            group.variables.insert(variable);
            group.proxies.extend(env.proxies.iter().copied());
        }
    }
    by.into_iter().map(|(path, group)| found(&path, group)).collect()
}

fn found(path: &Path, group: Trusting) -> Find {
    let list = |names: &BTreeSet<&str>| names.iter().copied().collect::<Vec<_>>().join(", ");
    let programs: Vec<String> = group.programs.iter().take(PROGRAMS_SHOWN).map(|p| format!("'{p}'")).collect();
    let mut evidence = vec![
        format!("programs: {}", programs.join(", ")),
        format!("distinct program names: {}", group.programs.len()),
        format!("processes: {}", group.pids.len()),
        format!("example process id: {}", group.pid),
        format!("certificate variables: {}", list(&group.variables)),
    ];
    if !group.proxies.is_empty() {
        evidence.push(format!("proxy variables: {}", list(&group.proxies)));
    }
    evidence.push(format!("certificate file (a name chosen on this computer, data): '{}'", clean::line(&path.to_string_lossy(), PATH_SHOWN)));
    evidence.push(attack_line(HOST_PROXY_CA));
    let hash = hex(&Sha256::digest(path.as_os_str().as_encoded_bytes()));
    Find {
        rule: HOST_PROXY_CA,
        severity: if group.proxies.is_empty() { rule_of(HOST_PROXY_CA).severity } else { Severity::High },
        what: hash[..12].to_string(),
        state: group.content,
        evidence,
    }
}
