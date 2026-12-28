//! What the agent may not touch of remote access (remote.md section 3.3; security work). Its files are credentials and its ports count as
//! KAgent's own API: refused in every mode (`boundary`, `own_api`). A command that names the program `kagent-gateway` or its unit, and a
//! write of the unit, get a card in every mode (`change`).

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use super::own_api::{hostname, ip, local, plain};
use super::Credential;
use crate::remote::{classify, AddressClass, RemoteSection, FOLDER, KEY_FILE};

pub const PROGRAM: &str = "kagent-gateway";
pub const UNIT: &str = "kagent-gateway.service";

/// The settings now in force; none: the defaults.
static SET: RwLock<Option<RemoteSection>> = RwLock::new(None);

/// The daemon says what `settings.remote` names, at its start and after a change.
pub fn follow(section: RemoteSection) {
    *SET.write().unwrap_or_else(|e| e.into_inner()) = Some(section);
}

/// The owner's own certificate and its key, each as written and where it really is.
pub(super) fn own_files() -> (Vec<PathBuf>, Vec<PathBuf>) {
    let set = SET.read().unwrap_or_else(|e| e.into_inner());
    let forms = |path: &str| match path {
        "" => Vec::new(),
        path => std::iter::once(super::lexical(Path::new(path))).chain(std::fs::canonicalize(path).ok()).collect(),
    };
    set.as_ref().map(|s| (forms(&s.cert_file), forms(&s.key_file))).unwrap_or_default()
}

/// The files the Gateway keeps in its folder. They are named, so that a search by name (`find -name tls.key`) and a path whose start is
/// not known meet them also where the folder is not there yet.
const FILES: [&str; 5] = [KEY_FILE, "tls.key", "tls.crt", "device-ca.key", "device-ca.crt"];

/// The credentials of remote access: the folder with every file in it, whatever its name, the hash of the Gateway key, the Paired devices,
/// the push credential and the owner's own key file.
pub(super) fn credentials(config: &Path) -> Vec<Credential> {
    let what = "a key or certificate of KAgent's Gateway";
    let folder = config.join(FOLDER);
    let there = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.path());
    let mut files: Vec<PathBuf> = FILES.iter().map(|n| folder.join(n)).chain(there).collect();
    files.sort();
    files.dedup();
    let mut out: Vec<Credential> = files.into_iter().map(|p| Credential::file(p, what)).collect();
    out.push(Credential { path: folder, what, folder: true });
    out.push(Credential::file(config.join("gateway-key.json"), "the record of KAgent's Gateway key"));
    out.push(Credential::file(config.join("remote-devices.json"), "the list of the owner's Paired devices"));
    out.push(Credential::file(config.join("remote-push.secret"), "the credential for messages to the owner's phone"));
    out.extend(own_files().1.into_iter().map(|p| Credential::file(p, "the key of the owner's own certificate")));
    out
}

/// The unit, or a file of a drop-in folder that applies to it, in any folder of systemd.
pub(super) fn is_unit(path: &Path) -> bool {
    let has = |names: &[&str]| path.components().any(|c| c.as_os_str().to_str().is_some_and(|s| names.contains(&s)));
    has(&["systemd"]) && has(&[UNIT, "kagent-gateway.service.d", "kagent-.service.d", "service.d"])
}

/// The unit in the owner's folder, for a name with a wildcard.
pub(super) fn unit_file(home: &Path) -> PathBuf {
    let config = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
    config.join("systemd/user").join(UNIT)
}

/// A command that names the program or its unit, however it is quoted.
pub(super) fn names_program(command: &str) -> bool {
    command.replace(['"', '\'', '\\'], "").contains(PROGRAM)
}

/// The Gateway's ports: the defaults and those now set.
pub(super) fn ports() -> Vec<u16> {
    let set = SET.read().unwrap_or_else(|e| e.into_inner());
    let mut out: Vec<u16> = set.iter().chain([&RemoteSection::default()]).flat_map(|s| [s.port, s.pairing_port]).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Whether the Gateway may answer on `host`. It listens on an address of the home network or a VPN, not on loopback, and which of those
/// addresses is this machine's changes: so every private address counts, beside this machine's own names and what the settings name.
pub(super) fn answers_on(host: &str) -> bool {
    let h = plain(host);
    let (own, at) = (hostname(), ip(&h));
    let near = at.is_some_and(|a| matches!(classify(a), AddressClass::Private | AddressClass::CarrierShared | AddressClass::LinkLocal));
    let named = |s: &RemoteSection| [&s.address, &s.advertise, &s.pairing_address].map(|n| plain(n)).iter().any(|n| !n.is_empty() && (*n == h || (at.is_some() && ip(n) == at)));
    near || local(&h) || (!own.is_empty() && h.strip_prefix(own.as_str()).is_some_and(|rest| rest.starts_with('.'))) || SET.read().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(named)
}
