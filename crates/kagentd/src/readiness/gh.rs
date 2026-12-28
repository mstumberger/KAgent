//! The guard through which KAgent runs the owner's `gh`, read only (pr-readiness.md section 5, security work). Five exact argv shapes
//! and nothing else: the only values that vary are a validated repository and a pull request number. The query is a constant pinned by
//! its SHA-256. The child's environment is cleared, its output is capped in size and time, and its stderr is cleaned before anyone sees
//! it. This is the only place of the readiness module that starts a process.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use kagent_core::tool::Redactor;
use regex::Regex;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt};

pub use super::values::{PrNumber, Repo};
use crate::local_models::router_binary::{find_binary, Binary, Owner};

pub const VIEW_FIELDS: &str = "number,state,isDraft,isCrossRepository,headRefName,headRefOid,baseRefName,mergeable,mergeStateStatus,reviewDecision,autoMergeRequest";
pub const CHECK_FIELDS: &str = "name,state,bucket,workflow";
pub const THREADS_QUERY: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){reviewThreads(first:100){pageInfo{hasNextPage} nodes{isResolved isOutdated}}}} rateLimit{remaining resetAt cost}}";
/// The SHA-256 of `THREADS_QUERY`; a test pins it too, so a change of the query needs a reviewed change of the test.
pub const THREADS_QUERY_SHA256: &str = "2ccafb2f1b98488f0b916148e5645fc2408cb864b5ca15995cca84542985f0a8";
/// The poll of the event triggers (triggers.md section 7): what changed on the open pull requests. No body, comment, log or check name.
pub const PULLS_QUERY: &str = "query($owner:String!,$name:String!){repository(owner:$owner,name:$name){id pullRequests(states:[OPEN],first:30,orderBy:{field:UPDATED_AT,direction:DESC}){nodes{number title isDraft isCrossRepository headRefName headRefOid createdAt updatedAt author{__typename login} authorAssociation labels(first:20){nodes{name}} statusCheckRollup{state} reviews(last:10){nodes{id submittedAt authorAssociation authorCanPushToRepository author{__typename login}}}}}} rateLimit{remaining resetAt cost}}";
/// The SHA-256 of `PULLS_QUERY`, pinned the same way.
pub const PULLS_QUERY_SHA256: &str = "3965c87b7a5ceb7bc977601356b11b13f3719602c7f0517d745e0e3425e8e554";
pub const HOST: &str = "github.com";
pub const TIMEOUT: Duration = Duration::from_secs(30);
pub const STDOUT_CAP: usize = 256 * 1024;
pub const STDERR_CAP: usize = 8 * 1024;
pub const DETAIL_MAX: usize = 300;

/// The variables taken from the daemon's environment when set; everything else is dropped.
pub const PASSED_ENV: [&str; 4] = ["HOME", "XDG_CONFIG_HOME", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"];
/// Where the owner's `gh` keeps its login when the owner moved it: passed only when it is an absolute path without control characters
/// (`config_dir_ok`). It cannot move the host: every argv names github.com.
pub const CONFIG_DIR: &str = "GH_CONFIG_DIR";
/// The variables the child always gets.
pub const FIXED_ENV: [(&str, &str); 7] = [
    ("PATH", "/usr/local/bin:/usr/bin:/bin"),
    ("LC_ALL", "C"),
    ("GH_PROMPT_DISABLED", "1"),
    ("GH_NO_UPDATE_NOTIFIER", "1"),
    ("NO_COLOR", "1"),
    ("GH_TELEMETRY", "false"),
    ("DO_NOT_TRACK", "1"),
];

/// The only commands the guard can build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GhCall {
    AuthStatus,
    View(Repo, PrNumber),
    Checks(Repo, PrNumber),
    Threads(Repo, PrNumber),
    /// The open pull requests that changed last (the event triggers).
    Pulls(Repo),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Auth,
    View,
    Checks,
    Threads,
    Pulls,
}

impl GhCall {
    /// The argv after the program: the table of pr-readiness.md section 5.2, literally.
    pub fn argv(&self) -> Vec<String> {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        match self {
            GhCall::AuthStatus => s(&["auth", "status", "--hostname", HOST]),
            GhCall::View(r, n) => s(&["pr", "view", &n.to_string(), "-R", &r.qualified(), "--json", VIEW_FIELDS]),
            GhCall::Checks(r, n) => s(&["pr", "checks", &n.to_string(), "-R", &r.qualified(), "--required", "--json", CHECK_FIELDS]),
            GhCall::Threads(r, n) => threads_argv(THREADS_QUERY, r, *n),
            GhCall::Pulls(r) => s(&["api", "--hostname", HOST, "graphql", "-f", &format!("query={PULLS_QUERY}"), "-f", &format!("owner={}", r.owner()), "-f", &format!("name={}", r.name())]),
        }
    }
}

fn threads_argv(query: &str, r: &Repo, n: PrNumber) -> Vec<String> {
    let q = format!("query={query}");
    let (o, m, k) = (format!("owner={}", r.owner()), format!("name={}", r.name()), format!("number={n}"));
    ["api", "--hostname", HOST, "graphql", "-f", &q, "-f", &o, "-f", &m, "-F", &k].iter().map(|x| x.to_string()).collect()
}

/// A read query: starts with `query(`, holds neither `mutation` nor `subscription` in any case, balanced braces, and exactly the
/// pinned text by its SHA-256.
pub fn is_read_query(text: &str) -> bool {
    is_pinned_query(text, THREADS_QUERY_SHA256)
}

fn is_pinned_query(text: &str, sha256: &str) -> bool {
    let low = text.to_ascii_lowercase();
    let mut depth = 0i64;
    let balanced = text.chars().all(|c| {
        depth += i64::from(c == '{') - i64::from(c == '}');
        depth >= 0
    }) && depth == 0;
    text.starts_with("query(") && !low.contains("mutation") && !low.contains("subscription") && balanced && sha256_hex(text) == sha256
}

pub fn sha256_hex(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Which of the five shapes `argv` is, checked again before every spawn: a future edit that builds argv another way is refused here.
/// Every shape names github.com itself (`-R github.com/<owner>/<name>`, `--hostname github.com`): a host-less one, which `gh` would send
/// to its configured default host, is refused.
fn shape(argv: &[String]) -> Option<Kind> {
    let a: Vec<&str> = argv.iter().map(String::as_str).collect();
    let repo_num = |n: &str, r: &str| PrNumber::parse(n).is_ok() && Repo::parse(r.strip_prefix(HOST).and_then(|x| x.strip_prefix('/')).unwrap_or("")).is_ok_and(|x| x.qualified() == r);
    match a.as_slice() {
        ["auth", "status", "--hostname", h] if *h == HOST => Some(Kind::Auth),
        ["pr", "view", n, "-R", r, "--json", f] if *f == VIEW_FIELDS && repo_num(n, r) => Some(Kind::View),
        ["pr", "checks", n, "-R", r, "--required", "--json", f] if *f == CHECK_FIELDS && repo_num(n, r) => Some(Kind::Checks),
        ["api", "--hostname", h, "graphql", "-f", q, "-f", o, "-f", m, "-F", k] if *h == HOST => {
            let (q, o, m, k) = (q.strip_prefix("query=")?, o.strip_prefix("owner=")?, m.strip_prefix("name=")?, k.strip_prefix("number=")?);
            let ok = is_read_query(q) && PrNumber::parse(k).is_ok() && Repo::parse(&format!("{o}/{m}")).is_ok();
            ok.then_some(Kind::Threads)
        }
        ["api", "--hostname", h, "graphql", "-f", q, "-f", o, "-f", m] if *h == HOST => {
            let (q, o, m) = (q.strip_prefix("query=")?, o.strip_prefix("owner=")?, m.strip_prefix("name=")?);
            (is_pinned_query(q, PULLS_QUERY_SHA256) && Repo::parse(&format!("{o}/{m}")).is_ok()).then_some(Kind::Pulls)
        }
        _ => None,
    }
}

fn last<'a>(base: &'a [(OsString, OsString)], key: &str) -> Option<&'a OsString> {
    base.iter().rev().find(|(n, _)| n == key).map(|(_, v)| v)
}

/// `GH_CONFIG_DIR` is used only as an absolute path in UTF-8 without control characters.
pub fn config_dir_ok(v: &OsString) -> bool {
    v.to_str().is_some_and(|s| s.starts_with('/') && !s.chars().any(char::is_control))
}

/// The daemon's environment sets `GH_CONFIG_DIR` to something the guard does not pass (so `gh` looks for its login elsewhere).
pub fn config_dir_refused(base: &[(OsString, OsString)]) -> bool {
    last(base, CONFIG_DIR).is_some_and(|v| !config_dir_ok(v))
}

/// The child's environment: only `PASSED_ENV` from `base`, `GH_CONFIG_DIR` when it passes `config_dir_ok`, then `FIXED_ENV`.
pub fn child_env(base: &[(OsString, OsString)]) -> Vec<(OsString, OsString)> {
    let mut out: Vec<(OsString, OsString)> = PASSED_ENV.iter().filter_map(|k| last(base, k).map(|v| (OsString::from(k), v.clone()))).collect();
    out.extend(last(base, CONFIG_DIR).filter(|v| config_dir_ok(v)).map(|v| (OsString::from(CONFIG_DIR), v.clone())));
    out.extend(FIXED_ENV.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))));
    out
}

/// `gh` in the absolute entries of `path_var`, refused when someone else could change it (local-models.md section 13.1).
pub fn find(path_var: Option<OsString>, owner: &Owner, stop: Option<&Path>) -> Binary {
    find_binary("gh", None, true, path_var, owner, stop)
}

/// The daemon's `gh`, looked up at each call (a file check, no spawn).
pub fn program(path_var: Option<OsString>) -> Binary {
    find(path_var, &Owner::of_this_process(), None)
}

/// Why a call gave no answer. Fixed codes: logs carry these, never `gh`'s words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Failure {
    /// Not in the table; nothing was started.
    Refused,
    GhMissing,
    NotLoggedIn,
    RateLimited,
    NotFound,
    TooLong,
    TimedOut,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    pub failure: Failure,
    /// `gh`'s stderr or the reason, redacted, cleaned and cut: for the owner's page only, never a log or a model.
    pub detail: String,
}

/// An answer: the exit code and stdout of an accepted call, and its stderr cleaned (it may hold a warning). AuthStatus: both empty,
/// its output is never read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GhOut {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    /// Checks only: `gh` said there are no (required) checks to report (`no_checks_reported`): the list is empty, not unreadable.
    pub no_checks: bool,
}

pub type ProgramSource = Arc<dyn Fn() -> Binary + Send + Sync>;

/// Runs the table's calls, one child at a time across all watches.
pub struct Runner {
    program: ProgramSource,
    cwd: PathBuf,
    base_env: Vec<(OsString, OsString)>,
    timeout: Duration,
    redact: Option<Redactor>,
    one: tokio::sync::Mutex<()>,
}

impl Runner {
    /// `cwd` is made empty and private (0700) when it is not there: no repository's `.git` is ever read. Production passes
    /// `std::env::vars_os().collect()` as `base_env` and a closure over `program` as `program`.
    pub fn new(program: ProgramSource, cwd: PathBuf, base_env: Vec<(OsString, OsString)>, redact: Option<Redactor>) -> std::io::Result<Runner> {
        use std::os::unix::fs::DirBuilderExt;
        if !cwd.is_dir() {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&cwd)?;
        }
        Ok(Runner { program, cwd, base_env, timeout: TIMEOUT, redact, one: tokio::sync::Mutex::new(()) })
    }

    /// A runner that never starts `gh` (its folder could not be made): every call answers `ghMissing` with `why`, and the page's
    /// "gh:" line says `why` (pr-readiness.md section 5.4). The daemon goes on.
    pub fn unusable(why: String) -> Runner {
        let program: ProgramSource = Arc::new(move || Binary::Refused { path: PathBuf::from("gh"), why: why.clone() });
        Runner { program, cwd: PathBuf::new(), base_env: Vec::new(), timeout: TIMEOUT, redact: None, one: tokio::sync::Mutex::new(()) }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Runner {
        self.timeout = timeout;
        self
    }

    /// The daemon's `GH_CONFIG_DIR` is set but not passed (pr-readiness.md section 5.3): a failed login then names that reason.
    pub fn config_dir_refused(&self) -> bool {
        config_dir_refused(&self.base_env)
    }

    /// Where `gh` is now (a file check, no spawn): for the page's "found at".
    pub fn binary(&self) -> Binary {
        (self.program)()
    }

    /// The only spawn of `gh` in the readiness module.
    pub async fn run(&self, call: &GhCall) -> Result<GhOut, Failed> {
        self.spawn_checked(call.argv()).await
    }

    /// The test seam: any argv goes through the same check as the table's.
    #[cfg(test)]
    pub(super) async fn run_argv(&self, argv: Vec<String>) -> Result<GhOut, Failed> {
        self.spawn_checked(argv).await
    }

    async fn spawn_checked(&self, argv: Vec<String>) -> Result<GhOut, Failed> {
        let fail = |failure, detail: &str| Failed { failure, detail: kagent_core::workflow::worktree::clean_line(detail, DETAIL_MAX) };
        let Some(kind) = shape(&argv) else { return Err(fail(Failure::Refused, "this gh command is not in KAgent's table")) };
        let program = match (self.program)() {
            Binary::Found(p) => p,
            Binary::Refused { why, .. } => return Err(fail(Failure::GhMissing, &why)),
            Binary::Missing => return Err(fail(Failure::GhMissing, "gh is not installed")),
        };
        let _one = self.one.lock().await;
        let mut cmd = kagent_core::footprint::tokio_command(&program);
        cmd.args(&argv).env_clear().envs(child_env(&self.base_env)).current_dir(&self.cwd).stdin(Stdio::null()).kill_on_drop(true);
        let quiet = kind == Kind::Auth;
        let pipe = || if quiet { Stdio::null() } else { Stdio::piped() };
        cmd.stdout(pipe()).stderr(pipe());
        let mut child = cmd.spawn().map_err(|e| fail(Failure::Error, &format!("gh could not be started: {e}")))?;
        let (out, err) = (child.stdout.take(), child.stderr.take());
        let work = async {
            let (o, e) = tokio::try_join!(read_capped(out, STDOUT_CAP, true), read_capped(err, STDERR_CAP, false))?;
            let status = child.wait().await.map_err(|_| Failure::Error)?;
            Ok::<_, Failure>((status.code(), o, e))
        };
        let read = tokio::time::timeout(self.timeout, work).await;
        let (code, stdout, stderr) = match read {
            Ok(Ok(v)) => v,
            Ok(Err(f)) => {
                let _ = child.kill().await;
                return Err(fail(f, if f == Failure::TooLong { "gh printed more than KAgent reads" } else { "gh could not be read" }));
            }
            Err(_) => {
                let _ = child.kill().await;
                return Err(fail(Failure::TimedOut, "gh did not answer in time"));
            }
        };
        let raw_err = String::from_utf8_lossy(&stderr).to_string();
        let detail = self.clean(&raw_err);
        let answered = match kind {
            Kind::Auth => code == Some(0),
            Kind::Checks => matches!(code, Some(0 | 1 | 8)),
            Kind::View | Kind::Threads | Kind::Pulls => code == Some(0),
        };
        if code == Some(4) || (kind == Kind::Auth && !answered) {
            return Err(Failed { failure: Failure::NotLoggedIn, detail });
        }
        if !answered {
            return Err(Failed { failure: classify(&raw_err), detail });
        }
        let no_checks = kind == Kind::Checks && code == Some(1) && stdout.is_empty() && no_checks_reported(&raw_err);
        let stdout = String::from_utf8(stdout).map_err(|_| fail(Failure::Error, "gh printed text that is not UTF-8"))?;
        Ok(GhOut { code, stdout, stderr: detail, no_checks })
    }

    /// stderr for the owner's page: escapes out, the redactor, GitHub token shapes out, one line, cleaned and cut.
    pub fn clean(&self, raw: &str) -> String {
        static ANSI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(\x07|\x1b\\)?").unwrap());
        static TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(gh[opsur]_[A-Za-z0-9_]{8,}|github_pat_[A-Za-z0-9_]{8,})").unwrap());
        let text = ANSI.replace_all(raw, "").to_string();
        let text = match &self.redact {
            Some(r) => r(&text),
            None => text,
        };
        let text = TOKEN.replace_all(&text, "<redacted: GitHub token>");
        let one: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        kagent_core::workflow::worktree::clean_line(&one.join(" "), DETAIL_MAX)
    }
}

/// `gh pr checks` found nothing to report: exactly one line `no required checks reported on the '<branch>' branch` (with `--required`
/// and none required) or `no checks reported on the '<branch>' branch` (none at all), from checks.go read 2026-12-23, UNVERIFIED on a real
/// run. Anchored on the fixed words at both ends; the branch between them is GitHub's text and is not read.
pub fn no_checks_reported(stderr: &str) -> bool {
    let line = stderr.strip_suffix('\n').unwrap_or(stderr);
    let inner = line.strip_prefix("no required checks reported on the '").or_else(|| line.strip_prefix("no checks reported on the '"));
    !line.contains('\n') && inner.and_then(|b| b.strip_suffix("' branch")).is_some_and(|b| !b.is_empty())
}

/// An error from lowercase stderr. The phrases are not documented (UNVERIFIED): a wrong guess changes the label, not the backoff.
pub fn classify(stderr: &str) -> Failure {
    let low = stderr.to_lowercase();
    if low.contains("rate limit") {
        Failure::RateLimited
    } else if low.contains("could not resolve") || low.contains("not found") {
        Failure::NotFound
    } else {
        Failure::Error
    }
}

/// At most `cap` bytes of `r`. Over the cap: `TooLong` when `refuse`, else the rest is read and dropped (so the child never blocks).
async fn read_capped<R: AsyncRead + Unpin>(r: Option<R>, cap: usize, refuse: bool) -> Result<Vec<u8>, Failure> {
    let Some(mut r) = r else { return Ok(Vec::new()) };
    let (mut buf, mut chunk) = (Vec::new(), vec![0u8; 16 * 1024]);
    loop {
        let n = r.read(&mut chunk).await.map_err(|_| Failure::Error)?;
        if n == 0 {
            return Ok(buf);
        }
        if buf.len() + n > cap {
            if refuse {
                return Err(Failure::TooLong);
            }
            let room = cap.saturating_sub(buf.len());
            buf.extend_from_slice(&chunk[..room.min(n)]);
        } else {
            buf.extend_from_slice(&chunk[..n]);
        }
    }
}

#[cfg(test)]
#[path = "gh_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "gh_checks_tests.rs"]
mod checks_tests;

#[cfg(test)]
#[path = "fake_gh_tests.rs"]
pub(crate) mod fake;
