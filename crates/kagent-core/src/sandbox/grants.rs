//! The folders the owner grants a sandboxed check, read-only (workflows.md section 23.4, security work). Typed by the owner, never
//! guessed: each is absolute, existing, a folder and canonical (symlinks resolved), and refused when it is `/`, the home folder or a
//! parent of it, the project, a parent of it or inside it, or equal to, inside or a parent of a path of the deny list. Checked when it
//! is set and again before every check: a grant that canonicalises to another path now is refused, never followed.

use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

/// At most this many grants per project.
pub const MAX_GRANTS: usize = 16;

/// Folders under the home folder that can never be granted, nor a parent of them, nor anything inside them.
const HOME_DENY: [&str; 12] = [".ssh", ".gnupg", ".config", ".local/share/kagent", ".local/share/keyrings", ".password-store", ".mozilla", ".pki", ".aws", ".kube", ".docker", ".local/share/gnome-shell"];

/// Folders of the system that can never be granted, nor a parent or a child of them (sockets, the session's runtime folder, kernel
/// files, the display servers' socket folders).
const SYSTEM_DENY: [&str; 7] = ["/run", "/proc", "/sys", "/dev", "/var/run", "/tmp/.X11-unix", "/tmp/.ICE-unix"];

/// Folders that can never be granted whole (nor a parent of them); a folder inside them can (a tool's cache under `/tmp`).
const SHARED_TEMP: [&str; 2] = ["/tmp", "/var/tmp"];

/// Credential files hidden inside a grant: relative to the home folder (`.cargo/credentials.toml` under a grant of `~/.cargo`), and by
/// name at the top of any grant (a `CARGO_HOME` elsewhere).
pub const MASKED_IN_HOME: [&str; 11] = [".cargo/credentials", ".cargo/credentials.toml", ".npmrc", ".netrc", ".git-credentials", ".pypirc", ".docker/config.json", ".m2/settings.xml", ".gradle/gradle.properties", ".aws", ".kube"];
const MASKED_BY_NAME: [&str; 6] = ["credentials", "credentials.toml", ".npmrc", ".netrc", ".git-credentials", ".pypirc"];

/// The paths a grant can never be, contain or lie in.
#[derive(Debug, Clone)]
pub struct Forbidden {
    home: PathBuf,
    deny: Vec<PathBuf>,
    whole: Vec<PathBuf>,
}

/// A path canonical when it exists, else made absolute lexically (`..` and `.` removed).
fn real_or_lexical(p: &Path) -> PathBuf {
    if let Ok(c) = std::fs::canonicalize(p) {
        return c;
    }
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// The user id of this process (the owner of `/proc/self`).
pub fn uid() -> u32 {
    std::fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(u32::MAX)
}

impl Forbidden {
    /// The deny list for `home`, plus `extra` (KAgent's own config and data folders) and `/run/user/<uid>`.
    pub fn new(home: &Path, extra: &[PathBuf]) -> Self {
        let home_real = real_or_lexical(home);
        let mut deny: Vec<PathBuf> = HOME_DENY.iter().map(|d| real_or_lexical(&home_real.join(d))).collect();
        deny.extend(extra.iter().map(|p| real_or_lexical(p)));
        deny.push(PathBuf::from(format!("/run/user/{}", uid())));
        deny.extend(SYSTEM_DENY.iter().map(|d| real_or_lexical(Path::new(d))));
        deny.sort();
        deny.dedup();
        let whole = SHARED_TEMP.iter().map(|d| real_or_lexical(Path::new(d))).collect();
        Self { home: home_real, deny, whole }
    }

    /// The deny list of the daemon's own home folder (`HOME`), with KAgent's folders under it.
    pub fn of_this_user(extra: &[PathBuf]) -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/root"));
        let mut all = vec![home.join(".config/kagent"), home.join(".local/share/kagent")];
        all.extend(extra.iter().cloned());
        Self::new(&home, &all)
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Every path of the deny list, canonical where it exists (for the page).
    pub fn deny(&self) -> &[PathBuf] {
        &self.deny
    }
}

/// `~/x` is the home folder's `x`; anything else is taken as typed.
pub fn expand(text: &str, home: &Path) -> PathBuf {
    match text.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if text == "~" => home.to_path_buf(),
        None => PathBuf::from(text),
    }
}

/// Is `a` the same as `b`, inside it, or a parent of it?
fn overlaps(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

/// The canonical folder of a grant the owner typed, or the sentence that refuses it (it names the grant and the rule).
pub fn check_grant(text: &str, project: Option<&Path>, f: &Forbidden) -> Result<PathBuf, String> {
    let typed = text.trim();
    if typed.is_empty() || typed.chars().any(char::is_control) || typed.chars().count() > 1000 {
        return Err(format!("'{typed}': a folder, 1 to 1000 characters"));
    }
    let path = expand(typed, &f.home);
    if !path.is_absolute() {
        return Err(format!("'{typed}' must be an absolute folder (or start with ~/)"));
    }
    let real = std::fs::canonicalize(&path).map_err(|_| format!("'{typed}' does not exist"))?;
    if !real.is_dir() {
        return Err(format!("'{typed}' is not a folder"));
    }
    if real == Path::new("/") {
        return Err(format!("'{typed}' is the whole system: never granted"));
    }
    if f.home.starts_with(&real) {
        return Err(format!("'{typed}' is the home folder or holds it: never granted (grant the toolchain's own folder, e.g. ~/.cargo)"));
    }
    if let Some(p) = project {
        let p = real_or_lexical(p);
        if overlaps(&real, &p) {
            return Err(format!("'{typed}' is the project, inside it or holds it: the task's own folder is mounted already, and a project cannot choose a grant"));
        }
    }
    if let Some(d) = f.deny.iter().find(|d| overlaps(&real, d)) {
        return Err(format!("'{typed}' is, holds or lies in {}, which a check never sees", d.display()));
    }
    if let Some(d) = f.whole.iter().find(|d| d.starts_with(&real)) {
        return Err(format!("'{typed}' is or holds {}, the machine's shared temporary folder, which a check never sees", d.display()));
    }
    Ok(real)
}

/// Before every check: the stored grant must still be the same canonical folder and still allowed.
pub fn recheck(stored: &Path, project: Option<&Path>, f: &Forbidden) -> Result<PathBuf, String> {
    let text = stored.to_string_lossy();
    let real = check_grant(&text, project, f)?;
    if real != stored {
        return Err(format!("the grant {} moved (it now leads to {}): it is not mounted; set it again on Settings -> Workflows -> Sandbox", stored.display(), real.display()));
    }
    Ok(real)
}

/// The credential files and folders inside `grant` that are hidden from a check: `(path, is a folder)`.
pub fn masks(grant: &Path, f: &Forbidden) -> Vec<(PathBuf, bool)> {
    let mut out: Vec<(PathBuf, bool)> = Vec::new();
    let candidates = MASKED_IN_HOME.iter().map(|m| f.home.join(m)).chain(MASKED_BY_NAME.iter().map(|m| grant.join(m)));
    for c in candidates {
        // A symlink is left as it is: its target is not mounted unless granted, and a mask must not follow it out of the grant.
        let Ok(meta) = std::fs::symlink_metadata(&c) else { continue };
        if !meta.file_type().is_symlink() && c.starts_with(grant) && c != grant && !out.iter().any(|(p, _)| *p == c) {
            out.push((c, meta.is_dir()));
        }
    }
    out
}

#[cfg(test)]
mod tests;
