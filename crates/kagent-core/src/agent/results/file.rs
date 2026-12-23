//! A big tool result saved to a file, and the preview the model gets instead (context.md sections 4.7 to 4.9): the cut, the file under
//! `<data>/task-out/<session id>/<call id>.txt`, whose session owns a path, and the removal of a session's files.

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

use crate::platform::open_flags::{O_DIRECTORY, O_NOFOLLOW, O_NONBLOCK};
use crate::sandbox::confine::fd_path;

use crate::util::{tail_str, truncate_str};

/// A result over this many bytes is saved to a file (a tool whose own limit is smaller keeps its limit).
pub const BIG_RESULT: usize = 8_000;
/// What the model gets of it: the first bytes and the last bytes.
pub const HEAD: usize = 2_000;
pub const TAIL: usize = 500;

/// A name that is one safe path component: letters, digits, `-` and `_`; anything else becomes `_`.
pub fn folder(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    if clean.is_empty() { "_".into() } else { clean }
}

/// The first `HEAD` bytes, a line that says how many are left out, the last `TAIL` bytes and the pointer to the saved file.
/// Cut on character boundaries; the pointer line is the last line.
pub fn preview(text: &str, saved: &Path) -> String {
    let head = truncate_str(text, HEAD);
    let rest = &text[head.len()..];
    let tail = tail_str(rest, TAIL);
    let left = rest.len() - tail.len();
    format!(
        "{head}\n[... {left} bytes left out ...]\n{tail}\nThe whole output ({} bytes) is saved: read_file {} (use start_line and max_lines).",
        text.len(),
        saved.display()
    )
}

/// Write `text` to `<dir>/<session>/<call>.txt` (the file 0600, the folders 0700) and return its path. Both names are cleaned by
/// `folder` (no `/`, no `..`: a call id comes from the provider). The session's folder and the file are opened without following a
/// link, and the file is cut only when it is a regular file with one name: a link or a hard link planted at either name is never
/// written through (context.md section 4.7).
pub fn save(dir: &Path, session: &str, call_id: &str, text: &str) -> std::io::Result<PathBuf> {
    let target = dir.join(folder(session));
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&target)?;
    let held = std::fs::OpenOptions::new().read(true).custom_flags(O_DIRECTORY | O_NOFOLLOW).open(&target)?;
    let name = format!("{}.txt", folder(call_id));
    let mut file = std::fs::OpenOptions::new().write(true).create(true).mode(0o600).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(fd_path(&held).join(&name))?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() > 1 {
        return Err(std::io::Error::other(format!("{name} is not a regular file with one name: not written")));
    }
    file.set_len(0)?;
    file.write_all(text.as_bytes())?;
    Ok(target.join(name))
}

/// The path without `.` and `..`, and with the links of what exists resolved.
fn resolved(path: &Path) -> PathBuf {
    if let Ok(real) = std::fs::canonicalize(path) {
        return real;
    }
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    // A file that is not there yet: its folder may be, and may be a link.
    match (out.parent().and_then(|p| std::fs::canonicalize(p).ok()), out.file_name()) {
        (Some(parent), Some(name)) => parent.join(name),
        _ => out,
    }
}

/// The session whose saved results hold `path`: `Some(id)` for a path inside `<dir>/<id>/`, `None` for any other path
/// (also for a file directly in `dir`, such as a background task's log).
pub fn owner_of(dir: &Path, path: &Path) -> Option<String> {
    let (dir, path) = (resolved(dir), resolved(path));
    let rest = path.strip_prefix(&dir).ok()?;
    let mut parts = rest.components();
    let first = parts.next()?;
    parts.next()?;
    Some(first.as_os_str().to_string_lossy().to_string())
}

/// Remove what a session saved. Nothing there is not an error.
pub fn remove_session(dir: &Path, session: &str) {
    let _ = std::fs::remove_dir_all(dir.join(folder(session)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_preview_is_head_gap_tail_and_the_pointer_and_never_splits_a_character() {
        let text = format!("{}{}{}", "a".repeat(1_999), "ž".repeat(5_000), "z".repeat(10));
        let out = preview(&text, Path::new("/d/s/c.txt"));
        let lines: Vec<&str> = out.split('\n').collect();
        assert_eq!(lines.len(), 4, "head, gap, tail, pointer: {out}");
        assert!(lines[0].starts_with(&"a".repeat(1_999)) && lines[0].len() <= HEAD, "the head is at most 2000 bytes (the character that would cross is left out)");
        assert!(lines[2].len() <= TAIL && lines[2].ends_with(&"z".repeat(10)));
        let total = text.len();
        let left = total - lines[0].len() - lines[2].len();
        assert_eq!(lines[1], format!("[... {left} bytes left out ...]"));
        assert_eq!(lines[3], format!("The whole output ({total} bytes) is saved: read_file /d/s/c.txt (use start_line and max_lines)."));
        assert!(out.len() < 3_000);
    }

    #[test]
    fn a_text_just_over_head_and_tail_counts_each_byte_once() {
        let text = "x".repeat(2_100);
        let out = preview(&text, Path::new("/p"));
        assert!(out.contains("[... 0 bytes left out ...]"), "{out}");
        let lines: Vec<&str> = out.split('\n').collect();
        assert_eq!(lines[0].len() + lines[2].len(), 2_100, "head and tail do not overlap");
    }

    #[test]
    fn the_file_is_0600_in_a_0700_folder_and_names_are_one_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = save(dir.path(), "sess-1", "call/../x", "hello").unwrap();
        assert_eq!(path, dir.path().join("sess-1").join("call____x.txt"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "hello");
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(dir.path().join("sess-1")).unwrap().permissions().mode() & 0o777, 0o700);
        let odd = save(dir.path(), "../..", "..", "x").unwrap();
        assert!(odd.starts_with(dir.path()) && odd.parent().unwrap() != dir.path(), "{odd:?}");
    }

    /// A link planted at the result's name, or at the session's folder, is not written through; nor a hard link.
    #[test]
    fn a_planted_link_at_the_result_name_is_not_written_through() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let target = outside.path().join("keep.txt");
        std::fs::write(&target, "the owner's").unwrap();
        std::fs::create_dir_all(dir.path().join("s1")).unwrap();
        std::os::unix::fs::symlink(&target, dir.path().join("s1/c1.txt")).unwrap();
        assert!(save(dir.path(), "s1", "c1", "agent output").is_err());
        std::os::unix::fs::symlink(outside.path(), dir.path().join("s2")).unwrap();
        assert!(save(dir.path(), "s2", "keep", "agent output").is_err(), "a session folder that is a link");
        std::fs::hard_link(&target, dir.path().join("s1/c2.txt")).unwrap();
        assert!(save(dir.path(), "s1", "c2", "agent output").is_err(), "a second name of another file");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "the owner's", "the link's target is unchanged");
        // A plain earlier result of the same name is replaced whole, as before.
        save(dir.path(), "s1", "c3", "a longer first text").unwrap();
        assert_eq!(std::fs::read_to_string(save(dir.path(), "s1", "c3", "short").unwrap()).unwrap(), "short");
    }

    #[test]
    fn a_path_belongs_to_the_session_whose_folder_it_is_in() {
        let dir = tempfile::tempdir().unwrap();
        let mine = save(dir.path(), "s1", "c1", "x").unwrap();
        assert_eq!(owner_of(dir.path(), &mine).as_deref(), Some("s1"));
        assert_eq!(owner_of(dir.path(), &dir.path().join("s1/../s2/c.txt")).as_deref(), Some("s2"), "dots are resolved first");
        assert_eq!(owner_of(dir.path(), &dir.path().join("bg_1.log")), None, "a file directly in the folder is no session's");
        assert_eq!(owner_of(dir.path(), Path::new("/etc/passwd")), None);
        // A link out of the folder is not inside it, a link into another session's folder is that session's.
        std::os::unix::fs::symlink(dir.path().join("s1"), dir.path().join("alias")).unwrap();
        assert_eq!(owner_of(dir.path(), &dir.path().join("alias/c1.txt")).as_deref(), Some("s1"));
    }

    #[test]
    fn removing_a_session_removes_its_files_only() {
        let dir = tempfile::tempdir().unwrap();
        let a = save(dir.path(), "a", "c", "x").unwrap();
        let b = save(dir.path(), "b", "c", "x").unwrap();
        remove_session(dir.path(), "a");
        assert!(!a.exists() && !a.parent().unwrap().exists() && b.exists());
        remove_session(dir.path(), "never");
    }
}
