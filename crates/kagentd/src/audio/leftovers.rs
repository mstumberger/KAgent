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

/// The folder the scan reads: `/proc`. A debug build never reads the real one (a test daemon touches nothing real): the folder `proc` in the
/// seam folder of the fake programs stands in, and without a seam there is none.
pub(super) fn proc_root() -> Option<std::path::PathBuf> {
    if cfg!(debug_assertions) {
        crate::seams::seam(super::pw::SEAM).map(|d| Path::new(&d).join("proc"))
    } else {
        Some(Path::new("/proc").to_path_buf())
    }
}

/// End each by its id (TERM; the programs end at once) with `kill`; the ids that were signalled. Without a `kill`, none.
pub(super) async fn end_with(kill: Option<&Path>, pids: &[u32]) -> Vec<u32> {
    let Some(kill) = kill else { return Vec::new() };
    let mut done = Vec::new();
    for pid in pids {
        let status = kagent_core::footprint::tokio_command(kill).args(["-TERM", &pid.to_string()]).stdin(std::process::Stdio::null()).status().await;
        if status.is_ok_and(|s| s.success()) {
            done.push(*pid);
        }
    }
    done
}

/// At the daemon's start: end what an earlier daemon left. Returns the ids that were ended.
pub(super) async fn sweep() -> Vec<u32> {
    let Some(root) = proc_root() else { return Vec::new() };
    let found = find(&root, std::process::id());
    if found.is_empty() {
        return found;
    }
    let kill = match kagent_core::platform::trusted::find("kill") {
        kagent_core::platform::trusted::Found::Trusted(p) => Some(p),
        _ => None,
    };
    end_with(kill.as_deref(), &found).await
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

    /// S10 of the second review: the sweep reports the processes it signalled, none without a `kill`, and a debug build reads no real /proc.
    #[tokio::test]
    async fn the_sweep_reports_only_what_it_signalled_and_a_debug_build_reads_no_real_proc() {
        let d = tempfile::tempdir().unwrap();
        kagent_core::testkit::write_program(d.path().join("kill"), "#!/bin/sh\necho \"$@\" >> \"$(dirname \"$0\")/kill.log\"\n[ \"$2\" != 101 ]\n");
        assert_eq!(end_with(None, &[100, 101]).await, Vec::<u32>::new(), "no kill: nothing ended, nothing said");
        let done = end_with(Some(&d.path().join("kill")), &[100, 101]).await;
        assert_eq!(done, vec![100], "101 was not signalled (kill failed)");
        assert_eq!(std::fs::read_to_string(d.path().join("kill.log")).unwrap().lines().collect::<Vec<_>>(), ["-TERM 100", "-TERM 101"]);
        let _g = crate::seams::test_guard();
        std::env::remove_var(super::super::pw::SEAM);
        assert_eq!(proc_root(), None, "a debug build without the seam reads no /proc");
        std::env::set_var(super::super::pw::SEAM, d.path());
        assert_eq!(proc_root(), Some(d.path().join("proc")), "the seam folder stands in");
        std::env::remove_var(super::super::pw::SEAM);
    }

    #[test]
    fn a_missing_or_broken_proc_is_no_leftover() {
        assert!(find(Path::new("/nonexistent-proc-folder"), 1).is_empty());
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("7")).unwrap();
        assert!(find(d.path(), 1).is_empty(), "a process folder with no files");
    }
}
