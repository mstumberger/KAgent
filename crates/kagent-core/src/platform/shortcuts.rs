//! The global shortcuts the desktop keeps, read-only (docs/specs/voice-audio.md rule 12): KDE's `kglobalshortcutsrc`. A file that is not
//! UTF-8 is read lossily and one over the cap is not read at all, so one bad byte or a padded file cannot turn a refusal off.

use std::io::Read;
use std::path::Path;

/// The most of the file that is read.
pub const CAP: u64 = 1024 * 1024;

/// The text of `path` as lossy UTF-8; empty when it is missing, unreadable or over `CAP`.
pub fn read_capped(path: &Path) -> String {
    let Ok(file) = std::fs::File::open(path) else { return String::new() };
    let mut bytes = Vec::new();
    if file.take(CAP + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > CAP {
        return String::new();
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// `~/.config/kglobalshortcutsrc` (or under `XDG_CONFIG_HOME`), read read-only.
pub fn kde_global_shortcuts() -> String {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")));
    base.map(|b| read_capped(&b.join("kglobalshortcutsrc"))).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_byte_does_not_lose_the_file_and_a_padded_file_is_not_read() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("rc");
        let mut bytes = b"[services][kagent-talk.desktop]\n_launch=Meta+Alt+T,none,x\n".to_vec();
        bytes.push(0xff);
        std::fs::write(&f, &bytes).unwrap();
        let text = read_capped(&f);
        assert!(text.contains("_launch=Meta+Alt+T"), "one bad byte, the rest is read: {text:?}");
        std::fs::write(&f, vec![b'a'; (CAP + 1) as usize]).unwrap();
        assert_eq!(read_capped(&f), "", "over the cap: not read");
        std::fs::write(&f, vec![b'a'; CAP as usize]).unwrap();
        assert_eq!(read_capped(&f).len() as u64, CAP, "at the cap: read");
        assert_eq!(read_capped(&d.path().join("missing")), "");
    }
}
