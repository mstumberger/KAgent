//! The one push (workflows.md section 30.7, security work): the only function in the workspace that starts a git transport. Exactly
//! `push --porcelain --no-verify --atomic --force-with-lease=refs/heads/<b>:<expected> <url> <sha>:refs/heads/<b>`, with every flag
//! of the hardened way (`super::FLAGS`), https and ssh allowed for this call only, the push options that could send more switched off,
//! no prompt, no askpass, a time limit, and the output cut and cleaned: a remote's words are data.

use std::io::Read;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use crate::workflow::push_names::{check_url, ref_problem};

/// The flags of this call only, after `super::FLAGS` (which hold `protocol.allow=never`): a protocol's own setting wins over it.
pub const PUSH_PRE: [&str; 12] = [
    "-c",
    "protocol.https.allow=always",
    "-c",
    "protocol.ssh.allow=always",
    "-c",
    "push.followTags=false",
    "-c",
    "push.recurseSubmodules=no",
    "-c",
    "push.gpgSign=false",
    "-c",
    "push.useBitmaps=false",
];
/// The fixed flags after `push`, in this order.
pub const PUSH_FLAGS: [&str; 3] = ["--porcelain", "--no-verify", "--atomic"];
pub const TIMEOUT: Duration = Duration::from_secs(120);
const MAX_OUTPUT: u64 = 64 * 1024;

/// What is pushed: the literal address recorded when the run started (never a remote's name, so no `remote.<name>.*` of the config
/// applies), KAgent's commit, the branch KAgent named, and the sha KAgent pushed before (`None`: the branch must not exist on the remote).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushCall {
    pub url: String,
    pub sha: String,
    pub branch: String,
    pub expected: Option<String>,
}

/// A test's stand-in for the owner's home (his global git config) and the file protocol for a bare repository made by the test. It
/// does not exist in a build of the daemon: nothing there can construct one, so no setting, definition or tool reaches it.
#[cfg(test)]
#[derive(Debug, Clone)]
pub struct Seam {
    pub home: std::path::PathBuf,
    pub allow_file: bool,
}

#[cfg(not(test))]
#[derive(Debug, Clone)]
pub enum Seam {}

impl Seam {
    #[cfg(test)]
    pub fn allows_file(&self) -> bool {
        self.allow_file
    }

    #[cfg(not(test))]
    pub fn allows_file(&self) -> bool {
        match *self {}
    }
}

fn full_id(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The arguments after `push`, after every check of section 30.7: an https or ssh address (a test's bare repository, an absolute path,
/// only with `file_ok`), a full commit id, a branch name under `refs/heads/`.
pub fn args(call: &PushCall, file_ok: bool) -> Result<Vec<String>, String> {
    let path_ok = file_ok && call.url.starts_with('/') && !call.url.chars().any(char::is_control);
    if !path_ok {
        check_url(&call.url)?;
    }
    if let Some(why) = ref_problem(&call.branch, false) {
        return Err(why);
    }
    if !full_id(&call.sha) || call.expected.as_deref().is_some_and(|e| !full_id(e)) {
        return Err("a push takes full commit ids only".into());
    }
    let lease = format!("--force-with-lease=refs/heads/{}:{}", call.branch, call.expected.as_deref().unwrap_or(""));
    let mut v: Vec<String> = PUSH_FLAGS.iter().map(|s| s.to_string()).collect();
    v.extend([lease, call.url.clone(), format!("{}:refs/heads/{}", call.sha, call.branch)]);
    Ok(v)
}

/// The full argv: `git -C <dir> FLAGS PUSH_PRE push <args>`.
pub fn argv(dir: &Path, call: &PushCall, seam: Option<&Seam>) -> Result<Vec<String>, String> {
    let file: &[&str] = if seam.is_some_and(Seam::allows_file) { &["-c", "protocol.file.allow=always"] } else { &[] };
    let pre: Vec<&str> = PUSH_PRE.iter().chain(file).copied().collect();
    let tail = args(call, seam.is_some_and(Seam::allows_file))?;
    let tail: Vec<&str> = tail.iter().map(String::as_str).collect();
    super::argv_any(dir, &pre, "push", &tail)
}

/// What the push said: done or not, git's reason for the ref, and the other lines, cleaned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushOut {
    pub done: bool,
    /// The porcelain flag of the ref (`*` new, ` ` fast-forward, `=` up to date, `!` refused), if git printed one.
    pub flag: Option<char>,
    /// git's summary of the ref (`[new branch]`, `[rejected] (stale info)`), cleaned.
    pub summary: String,
    /// The remote's and git's other lines, cleaned: at most 20 of 200 characters. Never the `To <url>` line.
    pub lines: Vec<String>,
}

/// Remove escape sequences, control and bidirectional characters, and cut: a remote's text is data.
pub fn clean(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // CSI `ESC [ ... final`, OSC `ESC ] ... BEL|ESC \`, or a two-character escape: all dropped.
            match chars.peek() {
                Some('[') => {
                    chars.next();
                    for n in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(n) = chars.next() {
                        if n == '\u{7}' || (n == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {
                    chars.next();
                }
            }
            continue;
        }
        if !crate::workflow::worktree::hides(c) {
            out.push(c);
        }
    }
    crate::agent::children::cut(out.trim(), max).to_string()
}

/// Read the porcelain output for `branch`: the line `<flag>\t<src>:refs/heads/<branch>\t<summary>` decides.
pub fn parse(stdout: &str, stderr: &str, success: bool, branch: &str) -> PushOut {
    let dst = format!(":refs/heads/{branch}");
    let mut flag = None;
    let mut summary = String::new();
    for line in stdout.lines() {
        let mut parts = line.splitn(3, '\t');
        let (f, refs, sum) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        if f.chars().count() == 1 && refs.ends_with(&dst) {
            flag = f.chars().next();
            summary = clean(sum, 200);
        }
    }
    let lines: Vec<String> = stderr.lines().chain(stdout.lines()).filter(|l| !l.starts_with("To ") && !l.contains(&dst) && l.trim() != "Done").map(|l| clean(l, 200)).filter(|l| !l.is_empty()).take(20).collect();
    let done = success && matches!(flag, Some('*' | ' ' | '=' | '+'));
    PushOut { done, flag, summary, lines }
}

/// The variables the push removes besides those of every call: the askpass programs, and git's traces, which would write the
/// transport (and an https credential header) to a file or the terminal.
pub fn removed_env(present: impl Iterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = ["GIT_ASKPASS", "SSH_ASKPASS", "GIT_CURL_VERBOSE", "GIT_TRACE_CURL", "GIT_TRACE_PACKET"].iter().map(|s| s.to_string()).collect();
    for k in present.filter(|k| k.starts_with("GIT_TRACE")) {
        if !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

/// Push. `Err` when refused before it starts or git could not run; a push the remote refused is `Ok` with `done == false`.
pub fn run(dir: &Path, call: &PushCall, seam: Option<&Seam>) -> Result<PushOut, String> {
    let argv = argv(dir, call, seam)?;
    crate::footprint::note_spawn("git");
    let mut cmd = super::bare_command(&argv);
    cmd.env("LC_ALL", "C");
    for k in removed_env(std::env::vars_os().map(|(k, _)| k.to_string_lossy().to_string())) {
        cmd.env_remove(k);
    }
    #[cfg(test)]
    if let Some(s) = seam {
        // The test's own home: its global config, never the owner's; no ssh agent, no system config.
        cmd.env("HOME", &s.home).env("XDG_CONFIG_HOME", s.home.join(".config")).env("GIT_CONFIG_NOSYSTEM", "1").env_remove("SSH_AUTH_SOCK");
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("git could not run: {e}"))?;
    let (mut so, mut se) = (child.stdout.take().expect("piped"), child.stderr.take().expect("piped"));
    let read = |r: &mut dyn Read| {
        let mut buf = Vec::new();
        let _ = r.take(MAX_OUTPUT).read_to_end(&mut buf);
        // Whatever is left is drained, so a talkative remote cannot block git on a full pipe.
        let _ = std::io::copy(r, &mut std::io::sink());
        buf
    };
    let (out, err, status) = std::thread::scope(|scope| {
        let a = scope.spawn(|| read(&mut so));
        let b = scope.spawn(|| read(&mut se));
        let deadline = Instant::now() + TIMEOUT;
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };
        (a.join().unwrap_or_default(), b.join().unwrap_or_default(), status)
    });
    let status = status.ok_or_else(|| format!("the push did not end in {} s and was stopped", TIMEOUT.as_secs()))?;
    Ok(parse(&String::from_utf8_lossy(&out), &String::from_utf8_lossy(&err), status.success(), &call.branch))
}

#[cfg(test)]
#[path = "push_tests.rs"]
mod tests;
