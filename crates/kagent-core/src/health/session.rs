//! The saved desktop session and the autostart entries that restore a program at login: pure
//! parsers and the pure edit that removes a group from a KDE session file.

use std::path::{Path, PathBuf};

use super::model::*;

/// `[Desktop Entry]` of an autostart file: `Name`, `Exec`, and whether it is switched off.
pub fn parse_desktop(text: &str) -> Option<(String, String, bool)> {
    let mut in_entry = false;
    let (mut name, mut exec, mut off) = (String::new(), String::new(), false);
    for l in text.lines() {
        let l = l.trim();
        if l.starts_with('[') {
            in_entry = l == "[Desktop Entry]";
        } else if in_entry {
            if let Some(v) = l.strip_prefix("Name=") {
                name = v.to_string();
            } else if let Some(v) = l.strip_prefix("Exec=") {
                exec = v.to_string();
            } else if l == "Hidden=true" || l == "X-GNOME-Autostart-enabled=false" {
                off = true;
            }
        }
    }
    (!exec.is_empty()).then_some((name, exec, off))
}

/// The groups of a KDE saved-session file (`[1]` with `program=` and `restartCommand=`), in order.
pub fn parse_session_groups(text: &str) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    let mut cur: Option<(String, String, String)> = None;
    for l in text.lines() {
        let l = l.trim();
        if let Some(g) = l.strip_prefix('[').and_then(|g| g.strip_suffix(']')) {
            out.extend(cur.take());
            cur = g.chars().all(|c| c.is_ascii_digit()).then(|| (g.to_string(), String::new(), String::new()));
        } else if let Some(c) = cur.as_mut() {
            if let Some(v) = l.strip_prefix("program=") {
                c.1 = v.to_string();
            } else if let Some(v) = l.strip_prefix("restartCommand[$e]=").or_else(|| l.strip_prefix("restartCommand=")) {
                c.2 = v.replace(',', " ");
            }
        }
    }
    out.extend(cur);
    out
}

/// The text without the numbered groups named in `drop`; the rest are renumbered from 1 and
/// `count=` of `[General]` is set to how many remain (that is how ksmserver reads the file).
pub fn remove_groups(text: &str, drop: &[String]) -> String {
    let mut blocks: Vec<(String, Vec<&str>)> = vec![(String::new(), Vec::new())];
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with('[') && t.ends_with(']') {
            blocks.push((t[1..t.len() - 1].to_string(), vec![l]));
        } else {
            blocks.last_mut().unwrap().1.push(l);
        }
    }
    let numbered = |name: &str| !name.is_empty() && name.chars().all(|c| c.is_ascii_digit());
    let kept: Vec<_> = blocks.into_iter().filter(|(n, _)| !(numbered(n) && drop.contains(n))).collect();
    let remaining = kept.iter().filter(|(n, _)| numbered(n)).count();
    let mut out = String::new();
    let mut next = 1;
    for (name, lines) in kept {
        for (i, l) in lines.iter().enumerate() {
            if i == 0 && numbered(&name) {
                out.push_str(&format!("[{next}]\n"));
                next += 1;
            } else if name == "General" && l.trim().starts_with("count=") {
                out.push_str(&format!("count={remaining}\n"));
            } else {
                out.push_str(l);
                out.push('\n');
            }
        }
    }
    out
}

/// Whether a restart command restores the crashed program `exe`: it has the program's file name as a
/// word of its command or lives in the same folder.
pub fn restores(command: &str, exe: &str) -> bool {
    let exe = exe.trim();
    if exe.is_empty() {
        return false;
    }
    let name = base_name(exe);
    let dir = Path::new(exe).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let words: Vec<&str> = command.split_whitespace().collect();
    words.iter().any(|w| base_name(w.trim_matches('"')) == name) || (dir.len() > 8 && words.iter().any(|w| Path::new(w.trim_matches('"')).starts_with(&dir)))
}

/// The entries that restore a program at login, from the files of `home`.
pub fn read_session(home: &Path) -> Vec<SessionEntry> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(home.join(".config/autostart")) {
        for e in rd.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "desktop")) {
            if let Some((name, command, off)) = std::fs::read_to_string(e.path()).ok().and_then(|t| parse_desktop(&t)) {
                if !off {
                    out.push(SessionEntry { kind: SessionKind::Autostart, file: e.path(), group: String::new(), name, command });
                }
            }
        }
    }
    if let Ok(rd) = std::fs::read_dir(home.join(".config/session")) {
        for e in rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())) {
            let p: PathBuf = e.path();
            // Backups this feature writes next to a file are not sessions.
            if p.to_string_lossy().contains(".kagent-bak-") {
                continue;
            }
            for (group, program, command) in std::fs::read_to_string(&p).map(|t| parse_session_groups(&t)).unwrap_or_default() {
                out.push(SessionEntry { kind: SessionKind::SavedSession, file: p.clone(), group, name: base_name(&program), command: if command.is_empty() { program } else { command } });
            }
        }
    }
    out.sort_by(|a, b| (&a.file, &a.group).cmp(&(&b.file, &b.group)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: &str = "[1]\nclientId=1\nprogram=jcef_helper\nrestartCommand[$e]=/opt/idea/jbr/lib/chrome_crashpad_handler,--monitor-self\n\n[2]\nclientId=2\nprogram=konsole\nrestartCommand=konsole\n\n[3]\nclientId=3\nprogram=chrome_crashpad_handler\nrestartCommand=/opt/idea/jbr/lib/chrome_crashpad_handler,--url=x\n\n[General]\ncount=3\nloginMode=restorePreviousLogout\n";

    #[test]
    fn groups_are_read_and_renumbered_when_removed() {
        let g = parse_session_groups(SESSION);
        assert_eq!(g.len(), 3);
        assert_eq!(g[1].1, "konsole");
        let out = remove_groups(SESSION, &["1".into(), "3".into()]);
        assert!(!out.contains("crashpad"), "{out}");
        assert!(out.contains("[1]\nclientId=2"), "{out}");
        assert!(out.contains("count=1") && out.contains("loginMode=restorePreviousLogout"), "{out}");
        assert_eq!(parse_session_groups(&out).len(), 1);
    }

    #[test]
    fn desktop_entry_and_restores() {
        let t = "[Desktop Entry]\nName=Helper\nExec=/opt/idea/jbr/lib/chrome_crashpad_handler --x\nHidden=false\n";
        let (n, e, off) = parse_desktop(t).unwrap();
        assert_eq!((n.as_str(), off), ("Helper", false));
        assert!(restores(&e, "/opt/idea/jbr/lib/jcef_helper"), "same folder");
        assert!(restores("konsole --x", "/usr/bin/konsole"), "same file name");
        assert!(!restores("konsole", "/usr/bin/firefox"));
        assert!(!restores("anything", ""));
        assert!(parse_desktop("[Desktop Entry]\nName=x\n").is_none());
    }
}
