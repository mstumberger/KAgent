//! The program of an entry (allow-list.md section 3.1): a bare name is looked up in a FIXED path, never in `$PATH`; the
//! file found is resolved and must be trusted: a regular executable owned by root, not writable by group or others, in
//! folders that are all owned by root and not writable by group or others. Nobody but root can then plant another
//! program in its place.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Where a bare program name is looked up, in this order. The daemon's `$PATH` is never read.
pub const FIXED_PATH: &[&str] = &["/usr/local/sbin", "/usr/local/bin", "/usr/sbin", "/usr/bin", "/sbin", "/bin"];

/// A program name as typed: letters, digits and `. _ + -`, not starting with `-` or `.`.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with(['-', '.'])
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
}

/// The resolved, trusted program a word names: `Err` says why not, in words.
pub fn resolve_program(word: &str) -> Result<PathBuf, String> {
    resolve_in(word, FIXED_PATH)
}

/// `resolve_program` with these folders in place of the fixed path (tests): the first folder that has the name decides,
/// and an untrusted file there is refused, never skipped for a later one.
pub(super) fn resolve_in(word: &str, path: &[&str]) -> Result<PathBuf, String> {
    let found = if word.contains('/') {
        if !word.starts_with('/') {
            return Err(format!("'{word}': a program is a bare name or an absolute path"));
        }
        PathBuf::from(word)
    } else {
        if !plain_name(word) {
            return Err(format!("'{word}' is not a program name"));
        }
        path.iter()
            .map(|d| Path::new(d).join(word))
            .find(|p| std::fs::symlink_metadata(p).is_ok())
            .ok_or_else(|| format!("'{word}' is not in the fixed path {} (the agent's PATH is never used)", FIXED_PATH.join(":")))?
    };
    let real = std::fs::canonicalize(&found).map_err(|_| format!("'{word}' does not exist"))?;
    trusted(&real)?;
    Ok(real)
}

/// Owned by root, not writable by group or others; for the file: a regular executable, not setuid or setgid.
pub(super) fn trusted(real: &Path) -> Result<(), String> {
    let meta = std::fs::metadata(real).map_err(|e| format!("{}: {e}", real.display()))?;
    if !meta.is_file() || meta.mode() & 0o111 == 0 {
        return Err(format!("{} is not an executable file", real.display()));
    }
    if meta.mode() & 0o6000 != 0 {
        return Err(format!("{} is setuid or setgid: it runs as another user (class A)", real.display()));
    }
    for p in std::iter::once(real).chain(real.ancestors().skip(1)) {
        let m = std::fs::metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
        if m.uid() != 0 || m.mode() & 0o022 != 0 {
            return Err(format!(
                "{} is not owned by root or can be written by others: another program could be put in its place",
                p.display()
            ));
        }
    }
    Ok(())
}
