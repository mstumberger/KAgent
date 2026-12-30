//! The command line, the environment, the scripts and the limits of the ssh connection (security-checks.md section 18.1).

use std::time::{Duration, Instant};

use kagent_core::testkit::write_program;

use super::server_rows::{self, Said, ROW_MAX};
use super::server_script::{PROOF_SCRIPT, ROWS, SCRIPT, SCRIPT_VERSION};
use super::server_ssh::{arguments, check_input, proof_input, Gone, Ssh, ANSWER_MAX, CHANGED_HOST, NOT_INSTALLED, PROOF_MAX, SSH_TIME, TOOK_TOO_LONG, TOO_BIG, UNKNOWN_HOST};
use super::tests_server_rig::Fake;

pub const TOKEN: &str = "0123456789abcdef0123456789abcdef";

fn fake(play: &str) -> (tempfile::TempDir, Fake) {
    let dir = tempfile::Builder::new().prefix("kagent-s4-").tempdir().unwrap();
    let fake = Fake::new(dir.path(), play);
    (dir, fake)
}

#[tokio::test]
async fn the_command_line_is_the_fixed_one() {
    let (_dir, f) = fake("printf ok");
    let answer = f.ssh.run("web-1.example", check_input(TOKEN).unwrap(), ANSWER_MAX).await.unwrap();
    assert_eq!((answer.status, answer.out.as_slice()), (0, b"ok".as_slice()));
    let mut expected = vec!["-T"];
    for o in ["BatchMode=yes", "StrictHostKeyChecking=yes", "ForwardAgent=no", "ForwardX11=no", "ClearAllForwardings=yes", "PermitLocalCommand=no", "ControlMaster=no", "ControlPath=none", "RequestTTY=no", "RemoteCommand=none", "ConnectTimeout=10", "ServerAliveInterval=15", "ServerAliveCountMax=2", "PasswordAuthentication=no", "KbdInteractiveAuthentication=no", "NumberOfPasswordPrompts=0", "UpdateHostKeys=no", "LogLevel=ERROR"] {
        expected.extend(["-o", o]);
    }
    expected.extend(["--", "web-1.example", "sh"]);
    let calls = f.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].arguments, expected);
}

#[tokio::test]
async fn an_alias_that_is_not_one_never_reaches_ssh() {
    let (_dir, f) = fake("printf ok");
    let long = "a".repeat(65);
    for alias in ["-oProxyCommand=id", "-v", "a b", "a;id", "$(id)", "a\nb", "user@host", "", &long] {
        assert!(arguments(alias).is_err(), "{alias}");
        assert!(matches!(f.ssh.run(alias, check_input(TOKEN).unwrap(), ANSWER_MAX).await, Err(Gone::Failed(_))), "{alias}");
    }
    assert!(f.calls().is_empty());
}

#[tokio::test]
async fn the_child_sees_only_the_five_names() {
    let (dir, f) = fake("printf ok");
    f.ssh.run("web1", check_input(TOKEN).unwrap(), ANSWER_MAX).await.unwrap();
    let mut env = f.calls().remove(0).environment;
    env.sort();
    let home = dir.path().join("home").display().to_string();
    let expected = [("HOME", home.as_str()), ("LANG", "C"), ("PATH", "/usr/local/bin:/usr/bin:/bin"), ("SSH_AUTH_SOCK", "/nonexistent/agent.sock"), ("USER", "owner")];
    assert_eq!(env, expected.map(|(k, v)| (k.to_string(), v.to_string())));
}

#[tokio::test]
async fn stdin_is_the_token_line_and_the_constant_script() {
    let (_dir, f) = fake("printf ok");
    f.ssh.run("web1", check_input(TOKEN).unwrap(), ANSWER_MAX).await.unwrap();
    assert_eq!(f.calls()[0].input, format!("T={TOKEN}\n{SCRIPT}"));
    for bad in ["", "abc", "0123456789abcdef0123456789abcde;", "$(id)56789abcdef0123456789abcdef"] {
        assert!(check_input(bad).is_err(), "{bad}");
    }
}

/// The words of a script that could change a server or bring something in.
#[test]
fn no_row_changes_anything_and_nothing_is_formatted_into_the_script() {
    let allowed_reads = ["apt-get -s -o Debug::NoLocking=1 upgrade", "command -v apt-get", "dnf -C -q updateinfo list --security", "command -v dnf", "command -v pacman"];
    for (id, command) in ROWS.iter().copied().chain([("proof", PROOF_SCRIPT)]) {
        let mut rest = command.replace("2>/dev/null", "").replace(">/dev/null", "");
        assert!(!rest.contains('>'), "{id}: a redirect to a file");
        // Folders and files that hold a program's name; a path to a program is not on this list and still counts.
        let paths = ["/var/cache/dnf", "/var/lib/pacman/sync", "/var/lib/apt/periodic/update-success-stamp", "/var/lib/apt/lists", "/.ssh/", "/etc/ssh/"];
        for read in allowed_reads.into_iter().chain(paths) {
            rest = rest.replace(read, "");
        }
        let words: Vec<&str> = rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).collect();
        for word in ["sudo", "su", "doas", "rm", "mv", "cp", "dd", "tee", "chmod", "chown", "kill", "pkill", "curl", "wget", "nc", "apt", "apt-get", "dnf", "yum", "pacman", "install", "update", "eval", "cat", "ssh", "scp", "sed", "awk", "xargs", "python", "perl", "sh", "bash"] {
            assert!(!words.contains(&word), "{id}: {word}");
        }
        for (at, _) in command.match_indices("systemctl ") {
            let then = &command[at + "systemctl ".len()..];
            assert!(command[..at].ends_with("command -v ") || then.starts_with("--failed ") || then.starts_with("is-active "), "{id}: {then}");
        }
        assert!(!command.contains("-delete") && !command.contains("-execdir"), "{id}");
        for (at, _) in command.match_indices("-exec ") {
            assert!(command[at..].starts_with("-exec stat "), "{id}");
        }
    }
    let source = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/seccheck/server_script.rs")).unwrap();
    for word in ["format!", "push_str", "String", "env!", "include!", "include_str!", ".to_string", " + ", "replace("] {
        assert!(!source.contains(word), "{word}");
    }
    assert!(!SCRIPT.contains("read -r") && SCRIPT.matches("$T").count() == 2 * ROWS.len());
}

/// The runner has one place that starts a program.
#[test]
fn the_runner_starts_one_program() {
    let source = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/seccheck/server_ssh.rs")).unwrap();
    assert_eq!(source.matches("Command::new").count(), 1);
}

/// The real script under `sh` with every program a stub: it parses, the token line is taken and every row has both of its markers.
#[test]
fn the_script_runs_under_sh_and_frames_every_row() {
    let dir = tempfile::Builder::new().prefix("kagent-s4-").tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for name in ["ss", "sshd", "grep", "apt-get", "dnf", "pacman", "uname", "ls", "sort", "tail", "stat", "systemctl", "ufw", "head", "nft", "docker", "find", "df", "journalctl", "cut"] {
        write_program(bin.join(name), format!("#!/bin/sh\necho stub-{name}\n"));
    }
    write_program(bin.join("timeout"), "#!/bin/sh\nshift\nexec \"$@\"\n");
    let mut child = std::process::Command::new("/bin/sh")
        .env_clear()
        .env("PATH", &bin)
        .env("HOME", dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut child.stdin.take().unwrap(), &check_input(TOKEN).unwrap()).unwrap();
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let rows = server_rows::parse(&text, TOKEN);
    for (id, _) in ROWS {
        assert!(text.contains(&format!("@{TOKEN} b {id}\n")) && text.contains(&format!("@{TOKEN} e {id} ")), "{id}: {}", String::from_utf8_lossy(&out.stderr));
    }
    assert!(matches!(rows.said("listen"), Said::Text(t) if t == "stub-ss"), "{:?}", rows.said("listen"));
    assert_eq!(rows.said("key-count"), Said::NotThere);
}

fn framed(token: &str, id: &str, text: &str, status: i32) -> String {
    format!("@{token} b {id}\n{text}\n\n@{token} e {id} {status}\n")
}

#[test]
fn a_marker_without_the_token_is_text_and_a_cut_row_is_not_checked() {
    let other = "f".repeat(32);
    let fake_rows = format!("one\n@{other} e listen 0\n@{other} b sshd-t\nPermitRootLogin no");
    let answer = framed(TOKEN, "listen", &fake_rows, 0) + &framed(TOKEN, "sshd-t", "x", 77) + &framed(TOKEN, "sshd-files", "", 78) + &format!("@{TOKEN} b apt\nInst a");
    let rows = server_rows::parse(&answer, TOKEN);
    assert!(matches!(rows.said("listen"), Said::Text(t) if t.contains("PermitRootLogin no")));
    assert_eq!(rows.said("sshd-t"), Said::NotChecked);
    assert_eq!(rows.said("sshd-files"), Said::NotThere);
    assert_eq!(rows.said("apt"), Said::NotChecked);
    assert_eq!(rows.said("dnf"), Said::NotChecked);
}

#[test]
fn a_row_over_its_cap_is_not_checked_and_the_next_one_is() {
    let big = "x\n".repeat(ROW_MAX);
    let rows = server_rows::parse(&(framed(TOKEN, "listen", &big, 0) + &framed(TOKEN, "sshd-t", "ok", 0)), TOKEN);
    assert_eq!(rows.said("listen"), Said::NotChecked);
    assert_eq!(rows.said("sshd-t"), Said::Text("ok"));
}

#[tokio::test]
async fn more_than_a_mebibyte_ends_the_connection() {
    let (_dir, f) = fake("head -c 5242880 /dev/zero; sleep 30");
    let began = Instant::now();
    assert_eq!(f.ssh.run("web1", check_input(TOKEN).unwrap(), ANSWER_MAX).await, Err(Gone::TooBig));
    assert!(began.elapsed() < Duration::from_secs(10));
}

/// Gone, or a zombie that waits to be reaped.
pub async fn ended(pid_file: &std::path::Path) -> bool {
    let pid = std::fs::read_to_string(pid_file).unwrap().trim().to_string();
    for _ in 0..200 {
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Err(_) => return true,
            Ok(stat) if stat.rsplit(") ").next().is_some_and(|s| s.starts_with('Z') || s.starts_with('X')) => return true,
            Ok(_) => tokio::time::sleep(Duration::from_millis(10)).await,
        }
    }
    false
}

#[tokio::test]
async fn the_time_limit_and_a_dropped_call_kill_ssh_and_its_child() {
    let (dir, mut f) = fake("sleep 30 & echo $! > \"$d/child\"; wait");
    f.ssh.time = Duration::from_secs(2);
    assert_eq!(f.ssh.run("web1", check_input(TOKEN).unwrap(), ANSWER_MAX).await, Err(Gone::Failed(TOOK_TOO_LONG)));
    assert!(ended(&dir.path().join("call0/child")).await);
    f.ssh.time = Duration::from_secs(30);
    let ssh = f.ssh.clone();
    let call = tokio::spawn(async move { ssh.run("web1", check_input(TOKEN).unwrap(), ANSWER_MAX).await });
    let child = dir.path().join("call1/child");
    while std::fs::read_to_string(&child).map_or(true, |s| !s.ends_with('\n')) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    call.abort();
    assert!(ended(&child).await);
}

#[tokio::test]
async fn what_ssh_says_of_its_own_failure_is_a_fixed_sentence() {
    let (_dir, f) = fake("echo 'Host key verification failed.' >&2; exit 255");
    let run = |f: &Fake| {
        let ssh = f.ssh.clone();
        async move { ssh.run("web1", check_input(TOKEN).unwrap(), ANSWER_MAX).await }
    };
    assert_eq!(run(&f).await, Err(Gone::Failed(UNKNOWN_HOST)));
    f.plays("echo 'WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!' >&2; echo 'Host key verification failed.' >&2; exit 255");
    assert_eq!(run(&f).await, Err(Gone::Failed(CHANGED_HOST)));
    f.plays("echo 'secret words from the server' >&2; exit 255");
    assert_eq!(run(&f).await, Err(Gone::Failed("ssh could not connect to the server")));
}

#[tokio::test]
async fn without_ssh_nothing_is_started() {
    let (dir, mut f) = fake("printf ok");
    f.ssh.programs = vec![dir.path().join("bin/no-such-ssh")];
    assert_eq!(f.ssh.run("web1", check_input(TOKEN).unwrap(), ANSWER_MAX).await, Err(Gone::NotInstalled));
    assert!(f.calls().is_empty());
}

#[test]
fn the_real_runner_looks_at_three_paths_and_the_proof_script_is_one_bounded_read() {
    let ssh = Ssh::system();
    assert_eq!(ssh.programs, ["/usr/bin/ssh", "/bin/ssh", "/usr/local/bin/ssh"].map(std::path::PathBuf::from));
    assert_eq!((ssh.time, SSH_TIME, PROOF_MAX, SCRIPT_VERSION), (SSH_TIME, Duration::from_secs(60), 200, 1));
    assert_eq!(proof_input(), b"head -c 200 -- \"$HOME/.kagent-check\"\n");
    assert_eq!((Gone::NotInstalled.why(), Gone::TooBig.why(), Gone::Failed(UNKNOWN_HOST).why()), (NOT_INSTALLED, TOO_BIG, UNKNOWN_HOST));
}
