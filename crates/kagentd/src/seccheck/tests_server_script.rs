//! The constant scripts of the server check (security-checks.md section 18.1 V3): what a row may hold, what the changed rows must say,
//! and the pin that makes a change of the script a change of its version.

use sha2::{Digest, Sha256};

use super::server_rows::{self, Said};
use super::server_script::{PROOF_SCRIPT, ROWS, SCRIPT, SCRIPT_VERSION};
use super::server_ssh::check_input;
use super::tests_server_rig::rows;

/// The script of this version. A change of the script fails here until the version is raised and the hash is taken again.
const PINNED: (u32, &str) = (6, "2647337548697a9ae96dbb644318f60ee905fb638efd519f4e028b1ebda9bcc0");

#[test]
fn script_is_pinned() {
    let hash: String = Sha256::digest(SCRIPT.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!((SCRIPT_VERSION, hash.as_str()), PINNED);
}

/// The first word or piece of a command that could change a server or bring something in.
fn changes(command: &str) -> Option<String> {
    let allowed_reads = ["apt-get -s -o Debug::NoLocking=1 -o Dir::Cache::pkgcache= -o Dir::Cache::srcpkgcache= upgrade --with-new-pkgs", "command -v apt-get", "dnf -C -q updateinfo list --security", "command -v dnf", "command -v pacman"];
    let mut rest = command.replace("2>/dev/null", "").replace(">/dev/null", "");
    if rest.contains('>') {
        return Some("a redirect to a file".into());
    }
    // Folders and files that hold a program's name; a path to a program is not on this list and still counts.
    let paths = ["/var/cache/dnf", "/var/lib/pacman/sync", "/var/lib/apt/periodic/update-success-stamp", "/var/lib/apt/lists", "/.ssh/", "/etc/ssh/"];
    for read in allowed_reads.into_iter().chain(paths) {
        rest = rest.replace(read, "");
    }
    let words: Vec<&str> = rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).collect();
    let forbidden = ["sudo", "su", "doas", "rm", "mv", "cp", "dd", "tee", "chmod", "chown", "kill", "pkill", "curl", "wget", "nc", "apt", "apt-get", "dnf", "yum", "pacman", "install", "update", "eval", "cat", "ssh", "scp", "sed", "awk", "xargs", "python", "perl", "sh", "bash", "flush", "delete", "disable", "enable", "restart", "reload", "stop", "start", "--force"];
    if let Some(word) = forbidden.iter().find(|w| words.contains(w)) {
        return Some(word.to_string());
    }
    if let Some(piece) = ["vacuum", "prune", "-delete", "-execdir"].iter().find(|p| command.contains(**p)) {
        return Some(piece.to_string());
    }
    for (at, _) in command.match_indices("systemctl ") {
        let then = &command[at + "systemctl ".len()..];
        if !(command[..at].ends_with("command -v ") || then.starts_with("--failed ") || then.starts_with("is-active ")) {
            return Some("systemctl".into());
        }
    }
    let other_exec = command.match_indices("-exec ").any(|(at, _)| !command[at..].starts_with("-exec stat "));
    other_exec.then(|| "-exec".into())
}

#[test]
fn no_row_changes_anything_and_nothing_is_formatted_into_the_script() {
    for (id, command) in ROWS.iter().copied().chain([("proof", PROOF_SCRIPT)]) {
        assert_eq!(changes(command), None, "{id}");
    }
    let source = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/seccheck/server_script.rs")).unwrap();
    for word in ["format!", "push_str", "String", "env!", "include!", "include_str!", ".to_string", " + ", "replace("] {
        assert!(!source.contains(word), "{word}");
    }
    assert!(!SCRIPT.contains("read -r") && SCRIPT.matches("$T").count() == 2 * ROWS.len());
}

#[test]
fn the_scan_sees_commands_that_would_change_a_server() {
    for bad in ["ufw disable", "nft flush ruleset", "journalctl --vacuum-size=1M", "docker system prune", "systemctl stop nginx", "ufw --force reset", "nft delete table x", "service ssh reload"] {
        assert!(changes(bad).is_some(), "{bad}");
    }
}

fn row(id: &str) -> &'static str {
    ROWS.iter().find(|r| r.0 == id).unwrap().1
}

#[test]
fn docker_row_is_pinned() {
    let command = row("docker");
    // No pid file: nothing is asked, so a stopped daemon is not woken through its socket.
    assert!(command.contains("\n[ -e /var/run/docker.pid ] || exit 77\n$L docker -H unix:///var/run/docker.sock ps "), "{command}");
    assert_eq!(command.matches("docker ").count(), 2, "{command}");
}

#[test]
fn a_docker_that_does_not_run_is_said_so() {
    let report = super::server_state::services(&rows(&[("docker", 77, "")])).report("web1");
    assert!(report.note.unwrap().contains("not checked (docker is not running): containers"));
    assert!(report.found.is_empty() && !report.unread.is_empty());
}

#[test]
fn apt_row_writes_no_cache() {
    let command = row("apt");
    for part in [" -s ", "-o Debug::NoLocking=1", "-o Dir::Cache::pkgcache= ", "-o Dir::Cache::srcpkgcache= ", "upgrade --with-new-pkgs"] {
        assert!(command.contains(part), "{part}: {command}");
    }
}

#[test]
fn key_count_has_a_time_limit() {
    assert!(row("key-count").contains("\n$L grep -cvE "));
}

/// A program that reads its input gets nothing of the script. bash takes a script from a pipe byte by byte, so a row that reads stdin
/// would swallow every later row there.
#[test]
fn row_reads_stdin() {
    let dir = tempfile::Builder::new().prefix("kagent-s4-").tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    kagent_core::testkit::write_program(bin.join("ss"), "#!/bin/sh\nwhile read -r line; do :; done\necho drained\n");
    // Only the stubs: a system folder behind them could hold the real programs.
    let token = "0123456789abcdef0123456789abcdef";
    let input = String::from_utf8(check_input(token).unwrap()).unwrap().replace(":/usr/sbin:/sbin", "");
    let mut child = std::process::Command::new("/bin/bash")
        .env_clear()
        .env("PATH", &bin)
        .env("HOME", dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut child.stdin.take().unwrap(), input.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let read = server_rows::parse(&text, token);
    for (id, _) in ROWS {
        assert!(read.status(id).is_some(), "{id}");
    }
    assert!(matches!(read.said("listen"), Said::Text(t) if t == "drained"));
}

/// The `envs` row against a fake `find`: its status 1 (a folder it could not search) is told apart from a full search.
#[test]
fn a_search_that_could_not_open_a_folder_has_its_own_status() {
    let dir = tempfile::Builder::new().prefix("kagent-s4-").tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for (name, body) in [("stat", "exit 0"), ("head", "while read -r line; do printf '%s\\n' \"$line\"; done")] {
        kagent_core::testkit::write_program(bin.join(name), format!("#!/bin/sh\n{body}\n"));
    }
    for (find, status) in [(0, 0), (1, 65), (124, 124)] {
        let program = bin.join("find");
        let _ = std::fs::remove_file(&program);
        kagent_core::testkit::write_program(&program, format!("#!/bin/sh\necho '644 www 1 /srv/a/.env'\nexit {find}\n"));
        let out = std::process::Command::new("/bin/sh").args(["-c", row("envs")]).env_clear().env("PATH", &bin).output().unwrap();
        assert_eq!((out.status.code(), String::from_utf8_lossy(&out.stdout).contains("/srv/a/.env")), (Some(status), true), "find {find}");
    }
}
