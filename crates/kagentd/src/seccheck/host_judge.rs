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
/// A bundle holds many more.
const CERTS_MAX: usize = 3;
/// A process name in an alert.
pub const COMM_SHOWN: usize = 15;
const PATH_SHOWN: usize = 160;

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

/// The hash of the file's content when it holds 1 to 3 certificates. The last component is not followed and only a regular file is
/// read; `O_NONBLOCK` keeps a pipe of that name from holding the pass.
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
    let held = bytes.windows(BEGIN.len()).filter(|w| *w == BEGIN).count();
    (1..=CERTS_MAX).contains(&held).then(|| hex(&Sha256::digest(&bytes)))
}

/// The ATT&CK line of a rule.
pub fn attack_line(rule: &str) -> String {
    let names: Vec<String> = rule_of(rule).attack.iter().filter_map(|id| ATTACK.iter().find(|a| a.0 == *id).map(|a| format!("{} {}", a.0, a.1))).collect();
    format!("ATT&CK (our mapping): {}", names.join(", "))
}

/// The processes of one program name that trust one certificate file.
#[derive(Default)]
struct Trusting {
    /// Of a process with a proxy variable, when there is one.
    pid: u32,
    content: String,
    processes: usize,
    variables: BTreeSet<&'static str>,
    proxies: BTreeSet<&'static str>,
}

/// `host-proxy-ca`: one find per program name and certificate file.
pub fn proxy_ca(seen: &Seen, trusted: &[String]) -> Vec<Find> {
    let mut read: HashMap<PathBuf, Option<String>> = HashMap::new();
    let mut by: BTreeMap<(String, PathBuf), Trusting> = BTreeMap::new();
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
            let group = by.entry((clean::line(&process.comm, COMM_SHOWN), path.clone())).or_default();
            if group.processes == 0 || (group.proxies.is_empty() && !env.proxies.is_empty()) {
                group.pid = process.pid;
            }
            group.content = content;
            group.processes += 1;
            group.variables.insert(variable);
            group.proxies.extend(env.proxies.iter().copied());
        }
    }
    by.into_iter().map(|((comm, path), group)| found(&comm, &path, &group)).collect()
}

fn found(comm: &str, path: &Path, group: &Trusting) -> Find {
    let list = |names: &BTreeSet<&str>| names.iter().copied().collect::<Vec<_>>().join(", ");
    let mut evidence = vec![
        format!("program: '{comm}'"),
        format!("process id: {}", group.pid),
        format!("processes: {}", group.processes),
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
        what: format!("{comm}:{}", &hash[..12]),
        state: group.content.clone(),
        evidence,
    }
}
