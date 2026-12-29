//! `settings.kube` (kubernetes.md section 3; security work): the clusters the owner listed, each a kubeconfig file and one context of it, and
//! the one switch. The whole section is a protected key: no model adds a cluster or turns it on. It holds no credential.

use std::fs::{File, OpenOptions};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

use kagent_core::platform::open_flags::{O_NOFOLLOW, O_NONBLOCK};
use serde::{Deserialize, Serialize};

use super::names;
use crate::sections::SectionError;
use crate::settings::Settings;

pub const KEY: &str = "kube";
pub const CLUSTERS_MAX: usize = 20;
/// The largest kubeconfig that is read.
pub const FILE_MAX: u64 = 1024 * 1024;
/// The kubeconfig of a cluster that names none.
pub const DEFAULT_FILE: &str = "~/.kube/config";
/// k3s keeps its own kubeconfig here, readable by root only: never read, by name or through a link.
const K3S_FOLDER: &str = "/etc/rancher";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct KubeSection {
    /// The one switch: off, no model sees the tool and every call is refused.
    pub enabled: bool,
    /// Empty: `kubectl` of the system's folders; else an absolute path (`platform::kubectl::find`).
    pub kubectl: String,
    pub clusters: Vec<KubeCluster>,
    /// Empty, or a name of `clusters`; with one cluster listed that one is the default.
    pub default_cluster: String,
    pub request_timeout_sec: u32,
    pub logs: KubeLogs,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct KubeCluster {
    /// The owner's own word for it.
    pub name: String,
    /// Empty: `DEFAULT_FILE`.
    pub kubeconfig: String,
    pub context: String,
    /// Shown in every answer; KAgent will never change such a cluster.
    pub production: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct KubeLogs {
    pub max_lines: u32,
    pub max_bytes: u32,
}

impl Default for KubeLogs {
    fn default() -> Self {
        Self { max_lines: 200, max_bytes: 65_536 }
    }
}

impl Default for KubeSection {
    fn default() -> Self {
        Self { enabled: false, kubectl: String::new(), clusters: Vec::new(), default_cluster: String::new(), request_timeout_sec: 15, logs: KubeLogs::default() }
    }
}

impl KubeCluster {
    /// The kubeconfig as the owner wrote it, or the default one.
    pub fn file(&self) -> &str {
        match self.kubeconfig.trim() {
            "" => DEFAULT_FILE,
            f => f,
        }
    }
}

impl KubeSection {
    /// On, with something to reach.
    pub fn active(&self) -> bool {
        self.enabled && !self.clusters.is_empty()
    }

    /// The name used when a call names no cluster.
    pub fn default_name(&self) -> Option<&str> {
        match self.clusters.as_slice() {
            _ if !self.default_cluster.is_empty() => Some(&self.default_cluster),
            [only] => Some(&only.name),
            _ => None,
        }
    }

    pub fn cluster(&self, name: &str) -> Option<&KubeCluster> {
        self.clusters.iter().find(|c| c.name == name)
    }

    pub fn validate(&self) -> Result<(), SectionError> {
        let bad = |message: String| Err(SectionError::Invalid { key: KEY.into(), message });
        let within = |n: u32, (min, max): (u32, u32), what: &str| if (min..=max).contains(&n) { Ok(()) } else { Err(SectionError::Invalid { key: KEY.into(), message: format!("{what} must be between {min} and {max}, not {n}") }) };
        within(self.request_timeout_sec, (5, 60), "requestTimeoutSec")?;
        within(self.logs.max_lines, (10, 1000), "logs.maxLines")?;
        within(self.logs.max_bytes, (4096, 262_144), "logs.maxBytes")?;
        if !self.kubectl.is_empty() && (!self.kubectl.starts_with('/') || kagent_core::safety::hidden_reason(&self.kubectl).is_some() || self.kubectl.chars().any(char::is_control)) {
            return bad("kubectl is empty or an absolute path".into());
        }
        if self.clusters.len() > CLUSTERS_MAX {
            return bad(format!("at most {CLUSTERS_MAX} clusters"));
        }
        for (i, c) in self.clusters.iter().enumerate() {
            if let Err(why) = names::cluster(&c.name).and_then(|_| names::context(&c.context)).and_then(|_| written_file(c.file()).map(|_| ())) {
                return bad(format!("cluster {}: {why}", i + 1));
            }
            if self.clusters[..i].iter().any(|o| o.name == c.name) {
                return bad(format!("two clusters are called '{}'", c.name));
            }
        }
        if !self.default_cluster.is_empty() && self.cluster(&self.default_cluster).is_none() {
            return bad("defaultCluster is empty or the name of a listed cluster".into());
        }
        if self.enabled && self.clusters.is_empty() {
            return bad("add a cluster before switching it on".into());
        }
        Ok(())
    }

    /// Every listed kubeconfig, for the token guard's list: also while the switch is off.
    pub fn files(&self) -> Vec<PathBuf> {
        self.clusters.iter().filter_map(|c| written_file(c.file()).ok()).collect()
    }
}

impl Settings {
    /// A section that cannot be read counts as the default: off.
    pub fn kube_config(&self) -> KubeSection {
        self.section::<KubeSection>(KEY).unwrap_or_default()
    }
}

/// The absolute path of a kubeconfig as written, or why it cannot be one. Nothing is opened.
pub fn written_file(raw: &str) -> Result<PathBuf, String> {
    if kagent_core::safety::hidden_reason(raw).is_some() || raw.chars().any(char::is_control) {
        return Err("the kubeconfig path holds a control or hidden character".into());
    }
    let path = match raw.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var_os("HOME").filter(|h| !h.is_empty()).ok_or("the home folder is not known")?).join(rest),
        None => PathBuf::from(raw),
    };
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err("the kubeconfig is an absolute path or starts with ~/, without '..'".into());
    }
    // kubectl reads `KUBECONFIG` as a list split at `:`.
    if raw.contains(':') {
        return Err("the kubeconfig path holds a ':'".into());
    }
    not_k3s(&path)?;
    Ok(path)
}

fn not_k3s(path: &Path) -> Result<(), String> {
    if path.starts_with(K3S_FOLDER) {
        return Err(format!("KAgent never reads {K3S_FOLDER}: copy the k3s kubeconfig to a file of your own and list that"));
    }
    Ok(())
}

/// The kubeconfig a call uses, checked again right before it: where its links lead, and, on the file that was opened, that it is a regular
/// file of the owner's or root's which nobody else can write.
pub fn check_file(raw: &str) -> Result<(PathBuf, File), String> {
    let written = written_file(raw)?;
    let real = std::fs::canonicalize(&written).map_err(|e| format!("the kubeconfig {raw} cannot be used: {}", if e.kind() == std::io::ErrorKind::NotFound { "it does not exist" } else { "it cannot be read" }))?;
    not_k3s(&real)?;
    let unread = |_| format!("the kubeconfig {raw} cannot be read");
    let file = OpenOptions::new().read(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(&real).map_err(unread)?;
    let meta = file.metadata().map_err(unread)?;
    if !meta.is_file() {
        return Err(format!("the kubeconfig {raw} is not a file"));
    }
    if meta.len() > FILE_MAX {
        return Err(format!("the kubeconfig {raw} is larger than 1 MiB"));
    }
    let me = kagent_core::sandbox::grants::uid();
    owned(raw, meta.uid(), me, meta.permissions().mode())?;
    Ok((real, file))
}

/// Who may own a kubeconfig and who may write it (pure): a changed one can run a program or send the sign-in elsewhere.
pub fn owned(raw: &str, uid: u32, me: u32, mode: u32) -> Result<(), String> {
    if uid != me && uid != 0 {
        Err(format!("the kubeconfig {raw} belongs to another user of this machine"))
    } else if mode & 0o022 != 0 {
        Err(format!("the kubeconfig {raw} can be written by others on this machine: a changed one can run a program (chmod go-w)"))
    } else {
        Ok(())
    }
}
