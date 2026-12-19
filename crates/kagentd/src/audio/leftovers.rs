//! What a crashed daemon leaves (voice-audio.md section 4, S7): a `pw-record` or `pw-play` (or `parec`, `pacat`) that carries KAgent's own
//! tag (`node.name=kagent_...`, `platform::audio::TAG`) in its arguments and whose parent is not a running `kagentd`. They are ended by
//! process id, one by one, never by program name alone. The scan reads a `/proc` folder it is given, so a test builds its own.

use std::path::Path;

use kagent_core::platform::audio::TAG;

const PROGRAMS: [&str; 4] = ["pw-record", "pw-play", "parec", "pacat"];

struct Proc {
    pid: u32,
    ppid: u32,
    comm: String,
    args: Vec<String>,
}

fn read(root: &Path, pid: u32) -> Option<Proc> {
    let dir = root.join(pid.to_string());
    let args = std::fs::read(dir.join("cmdline")).ok()?.split(|b| *b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
    let stat = std::fs::read_to_string(dir.join("stat")).ok()?;
    // `pid (comm) S ppid ...`: the comm may hold spaces and brackets, so the fields start after the last `)`.
    let ppid = stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()?;
    let comm = std::fs::read_to_string(dir.join("comm")).unwrap_or_default().trim().to_string();
    Some(Proc { pid, ppid, comm, args })
}

/// The process ids of the leftovers under `root`, never `own_pid` or a child of a live `kagentd` (the owner's own session of audio is its
/// child; so is a test daemon's).
pub(super) fn find(root: &Path, own_pid: u32) -> Vec<u32> {
    let Ok(rd) = std::fs::read_dir(root) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        if pid == own_pid {
            continue;
        }
        let Some(p) = read(root, pid) else { continue };
        let program = p.args.first().and_then(|a| a.rsplit('/').next()).unwrap_or("");
        if !PROGRAMS.contains(&program) || !p.args.iter().any(|a| a.contains(TAG)) {
            continue;
        }
        if read(root, p.ppid).is_some_and(|parent| parent.comm == "kagentd") {
            continue;
        }
        out.push(p.pid);
    }
    out.sort_unstable();
    out
}

/// End each by its id (TERM; the programs end at once).
pub(super) async fn end(pids: &[u32]) {
    let kill = match kagent_core::platform::trusted::find("kill") {
        kagent_core::platform::trusted::Found::Trusted(p) => p,
        _ => return,
    };
    for pid in pids {
        let _ = kagent_core::footprint::tokio_command(&kill).args(["-TERM", &pid.to_string()]).stdin(std::process::Stdio::null()).status().await;
    }
}

/// At the daemon's start: end what an earlier daemon left. Returns the ids.
pub(super) async fn sweep() -> Vec<u32> {
    let found = find(Path::new("/proc"), std::process::id());
    end(&found).await;
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(root: &Path, pid: u32, ppid: u32, comm: &str, args: &[&str]) {
        let d = root.join(pid.to_string());
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("cmdline"), args.iter().flat_map(|a| a.bytes().chain([0])).collect::<Vec<u8>>()).unwrap();
        std::fs::write(d.join("stat"), format!("{pid} ({comm}) S {ppid} 1 1 0 -1\n")).unwrap();
        std::fs::write(d.join("comm"), format!("{comm}\n")).unwrap();
    }

    #[test]
    fn only_a_tagged_audio_program_without_a_live_kagentd_parent_is_a_leftover() {
        let d = tempfile::tempdir().unwrap();
        let tag = "{ application.name=KAgent node.name=kagent_voice_capture }";
        proc(d.path(), 100, 1, "pw-record", &["/usr/bin/pw-record", "--raw", "-P", tag, "-"]);
        proc(d.path(), 101, 1, "pw-play", &["pw-play", "--raw", "-P", "{ node.name=kagent_voice_play }", "-"]);
        proc(d.path(), 102, 50, "pw-record", &["pw-record", "-P", tag, "-"]);
        proc(d.path(), 50, 1, "kagentd", &["kagentd", "serve"]);
        proc(d.path(), 103, 1, "pw-record", &["pw-record", "--target", "alsa_input.x", "-"]);
        proc(d.path(), 104, 1, "firefox", &["firefox", "-P", tag]);
        proc(d.path(), 105, 70, "pw-record", &["pw-record", "-P", tag, "-"]);
        proc(d.path(), 70, 1, "bash", &["bash"]);
        proc(d.path(), 106, 1, "pw-record", &["pw-record", "-P", tag, "-"]);
        assert_eq!(find(d.path(), 106), vec![100, 101, 105], "tagged, parent not a kagentd; not mine, not another program, not an untagged recorder");
    }

    #[test]
    fn a_missing_or_broken_proc_is_no_leftover() {
        assert!(find(Path::new("/nonexistent-proc-folder"), 1).is_empty());
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("7")).unwrap();
        assert!(find(d.path(), 1).is_empty(), "a process folder with no files");
    }
}
