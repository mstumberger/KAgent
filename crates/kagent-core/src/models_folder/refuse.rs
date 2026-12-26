//! The values `models.dir` may never take (`models-folder.md` section 1): pure over the path and the places it is compared with, so the
//! setting's check, the open of the root and the tests use one list.

use std::path::{Path, PathBuf};

/// System folders: neither they nor anything under them hold the models folder.
const SYSTEM: [&str; 15] = ["/usr", "/etc", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32", "/boot", "/proc", "/sys", "/dev", "/var", "/opt", "/srv"];
/// Temporary folders (RAM here, or shared with every user).
const TEMP: [&str; 3] = ["/tmp", "/var/tmp", "/dev/shm"];

/// What a path is compared with.
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// The home folder.
    pub home: Option<PathBuf>,
    /// The daemon's user name: `/run/media/<user>/...` is the desktop's mounts.
    pub user: Option<String>,
    /// KAgent's own folders (`<config>`, `<data>`).
    pub kagent: Vec<PathBuf>,
    /// KAgent's source checkout, when the daemon runs from one.
    pub source: Option<PathBuf>,
    /// The sandbox's deny list under the home (`~/.ssh`, `~/.config`, ...).
    pub deny: Vec<PathBuf>,
    /// Tests only: a temporary folder is not refused (their folders are there). Never set outside a test.
    pub allow_temp: bool,
}

impl Places {
    /// The places of this process: the home folder, the user, the deny list of the sandbox grants; KAgent's folders and the source
    /// checkout are given by the caller (the daemon knows them).
    pub fn of_this_process(home: Option<&Path>, kagent: &[PathBuf], source: Option<PathBuf>) -> Places {
        let uid = crate::sandbox::grants::uid();
        let user = crate::fsperm::user_name(uid, &std::fs::read_to_string("/etc/passwd").unwrap_or_default());
        let deny = home.map(|h| crate::sandbox::grants::Forbidden::new(h, &[]).deny().to_vec()).unwrap_or_default();
        Places { home: home.map(Path::to_path_buf), user, kagent: kagent.to_vec(), source, deny, allow_temp: false }
    }
}

/// Why `path` (absolute, `~` already read) is never the models folder; `None` when it may be.
pub fn refused(path: &Path, places: &Places) -> Option<String> {
    let shown = path.display();
    let under = |p: &str| path.starts_with(p);
    if path == Path::new("/") {
        return Some("/ is the whole system, not a models folder".into());
    }
    if let Some(home) = &places.home {
        if home.starts_with(path) {
            return Some(format!("{shown} is the home folder or a folder above it: choose a folder inside it, such as ~/models"));
        }
    }
    if !places.allow_temp && TEMP.iter().any(|t| under(t)) {
        return Some(format!("{shown} is a temporary folder (in memory, or shared with every user)"));
    }
    if SYSTEM.iter().any(|s| under(s)) || under("/root") {
        return Some(format!("{shown} is a system folder"));
    }
    if under("/run") {
        let media = places.user.as_ref().map(|u| Path::new("/run/media").join(u));
        let mounted = media.as_ref().is_some_and(|m| path.starts_with(m) && path != m.as_path());
        if !mounted {
            return Some(format!("{shown} is under /run: only a disk the desktop mounted (/run/media/<you>/<disk>/...) may hold the models folder"));
        }
    }
    if let Some(k) = places.kagent.iter().find(|k| path.starts_with(k) || k.starts_with(path)) {
        return Some(format!("{shown} is KAgent's own folder {} or holds it", k.display()));
    }
    if places.source.as_ref().is_some_and(|s| path.starts_with(s)) {
        return Some(format!("{shown} is inside KAgent's source checkout"));
    }
    if let Some(d) = places.deny.iter().find(|d| path.starts_with(d) || d.starts_with(path)) {
        return Some(format!("{shown} is or holds {}, a folder KAgent never uses", d.display()));
    }
    None
}
