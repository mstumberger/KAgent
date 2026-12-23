//! What a collector may touch of the machine: a home folder, a `PATH` and programs run with a time and a size limit. The tests give it a
//! temporary home and a temporary `PATH` with fake programs; nothing else of the machine is reachable through it.

use std::ffi::OsString;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::io::AsyncReadExt;

/// Output of a program is cut here.
pub const OUTPUT_CAP: usize = 1 << 20;
/// A history file is read from its last this many bytes.
pub const FILE_TAIL: u64 = 4 << 20;

#[derive(Debug, Clone)]
pub struct Sys {
    pub home: PathBuf,
    /// The directories programs are looked for in; none: the process's `PATH`.
    pub path: Option<OsString>,
    pub timeout: Duration,
}

impl Sys {
    pub fn real() -> Self {
        Self { home: dirs::home_dir().unwrap_or_default(), path: None, timeout: Duration::from_secs(10) }
    }

    pub fn with_timeout(&self, secs: u32) -> Self {
        Self { timeout: Duration::from_secs(u64::from(secs.max(1))), ..self.clone() }
    }

    /// A path under the home folder.
    pub fn at(&self, rel: &str) -> PathBuf {
        self.home.join(rel)
    }

    /// The program's file in `PATH`, when there is one.
    pub fn which(&self, program: &str) -> Option<PathBuf> {
        let dirs = self.path.clone().or_else(|| std::env::var_os("PATH"))?;
        std::env::split_paths(&dirs).map(|d| d.join(program)).find(|p| p.is_file())
    }

    /// Runs `program args` with no input, in `cwd` when given, and returns what it printed (cut at [`OUTPUT_CAP`]). A program that is not
    /// there, that fails or that runs longer than the limit is an `Err` that says so.
    pub async fn run(&self, program: &str, args: &[&str], cwd: Option<&Path>) -> Result<String, String> {
        let Some(path) = self.which(program) else { return Err(format!("{program} is not installed")) };
        let mut cmd = kagent_core::footprint::tokio_command(&path);
        cmd.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
        // The daemon's environment is not inherited: a token or debug variable in it must not reach `gh` or `git` (time-tracker.md 11.2).
        cmd.env_clear().envs(child_env(std::env::vars_os(), self.path.as_deref()));
        if let Some(c) = cwd {
            cmd.current_dir(c);
        }
        // A program file that was written a moment ago can be "busy" for a few milliseconds while another thread forks.
        let mut tries = 0;
        let mut child = loop {
            match cmd.spawn() {
                Ok(c) => break c,
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 20 => {
                    tries += 1;
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                Err(e) => return Err(format!("{program} did not start: {e}")),
            }
        };
        let mut out = child.stdout.take().ok_or("no output")?;
        let work = async {
            let mut buf = Vec::new();
            let _ = (&mut out).take(OUTPUT_CAP as u64).read_to_end(&mut buf).await;
            let status = child.wait().await;
            (buf, status)
        };
        match tokio::time::timeout(self.timeout, work).await {
            Err(_) => Err(format!("{program} took longer than {} s", self.timeout.as_secs())),
            Ok((buf, Ok(status))) if status.success() => Ok(String::from_utf8_lossy(&buf).into_owned()),
            Ok((_, Ok(status))) => Err(format!("{program} failed ({status})")),
            Ok((_, Err(e))) => Err(format!("{program}: {e}")),
        }
    }
}

/// Variables passed from the daemon to the programs when they are set.
const PASSED: [&str; 8] = ["HOME", "PATH", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS", "USER"];
/// Passed too (kept apart only to stay on one line).
const PASSED_MORE: [&str; 1] = ["LOGNAME"];
/// Fixed values every program gets.
const FIXED: [(&str, &str); 7] = [
    ("LC_ALL", "C"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GH_PROMPT_DISABLED", "1"),
    ("NO_COLOR", "1"),
    ("GH_NO_UPDATE_NOTIFIER", "1"),
    ("GIT_PAGER", "cat"),
    ("PAGER", "cat"),
];

/// The whole environment of a program the collectors run: the named variables of `parent` that are set, `path` instead of its `PATH` when
/// given, and the fixed values. Nothing else of `parent` (no `GH_TOKEN`, `GH_DEBUG`, `GIT_*`, `LD_*`).
pub fn child_env(parent: impl Iterator<Item = (OsString, OsString)>, path: Option<&std::ffi::OsStr>) -> Vec<(OsString, OsString)> {
    let mut out: Vec<(OsString, OsString)> = parent.filter(|(k, _)| k.to_str().is_some_and(|k| PASSED.contains(&k) || PASSED_MORE.contains(&k))).collect();
    if let Some(p) = path {
        out.retain(|(k, _)| k != "PATH");
        out.push(("PATH".into(), p.to_owned()));
    }
    out.retain(|(k, _)| !FIXED.iter().any(|(f, _)| k == f));
    out.extend(FIXED.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))));
    out
}

/// The last `max` bytes of a file as text (the first, partial line dropped when it was cut); `Err` says why it cannot be read.
pub fn tail(path: &Path, max: u64) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    let cut = len > max;
    if cut {
        f.seek(SeekFrom::Start(len - max)).map_err(|e| e.to_string())?;
    }
    let mut buf = Vec::new();
    f.take(max).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    Ok(if cut { text.split_once('\n').map(|(_, rest)| rest.to_string()).unwrap_or_default() } else { text })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_file_is_read_from_its_end_without_a_broken_first_line() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h");
        std::fs::write(&p, "first line\nsecond line\nthird line\n").unwrap();
        assert_eq!(tail(&p, 1000).unwrap(), "first line\nsecond line\nthird line\n");
        assert_eq!(tail(&p, 15).unwrap(), "third line\n");
        assert!(tail(&dir.path().join("none"), 10).is_err());
    }

    #[tokio::test]
    async fn a_missing_program_a_failure_and_a_slow_one_are_named() {
        let dir = tempfile::tempdir().unwrap();
        let script = |name: &str, body: &str| {
            let p = dir.path().join(name);
            kagent_core::testkit::write_program(&p, format!("#!/bin/sh\n{body}\n"));
        };
        script("fine", "echo hello");
        script("bad", "exit 3");
        script("slow", "exec /bin/sleep 5");
        let sys = Sys { home: dir.path().to_path_buf(), path: Some(dir.path().into()), timeout: Duration::from_millis(300) };
        assert_eq!(sys.run("fine", &[], None).await.unwrap().trim(), "hello");
        assert!(sys.run("bad", &[], None).await.unwrap_err().contains("failed"));
        assert!(sys.run("slow", &[], None).await.unwrap_err().contains("longer than"));
        assert_eq!(sys.run("nope", &[], None).await.unwrap_err(), "nope is not installed");
    }

    fn names(env: &[(OsString, OsString)]) -> Vec<String> {
        let mut n: Vec<String> = env.iter().map(|(k, _)| k.to_string_lossy().into_owned()).collect();
        n.sort();
        n
    }

    #[test]
    fn the_child_environment_is_the_named_list_and_nothing_of_the_daemon_besides() {
        let parent: Vec<(OsString, OsString)> = [
            ("HOME", "/h"), ("PATH", "/usr/bin"), ("XDG_RUNTIME_DIR", "/run/user/1"), ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/x"), ("USER", "u"),
            ("GH_TOKEN", "secret"), ("GITHUB_TOKEN", "secret"), ("GH_ENTERPRISE_TOKEN", "secret"), ("GITHUB_ENTERPRISE_TOKEN", "secret"), ("GH_DEBUG", "api"),
            ("DEBUG", "1"), ("GH_HOST", "evil"), ("GH_CONFIG_DIR", "/evil"), ("GIT_ASKPASS", "/evil"), ("SSH_ASKPASS", "/evil"), ("GIT_SSH", "/evil"),
            ("GIT_SSH_COMMAND", "/evil"), ("GIT_CONFIG_COUNT", "1"), ("GIT_CONFIG_GLOBAL", "/evil"), ("GIT_TRACE", "1"), ("GIT_TRACE_CURL", "1"),
            ("GIT_EXTERNAL_DIFF", "/evil"), ("EDITOR", "vi"), ("VISUAL", "vi"), ("LD_PRELOAD", "/evil.so"), ("LD_LIBRARY_PATH", "/evil"),
            ("LC_ALL", "de_DE"), ("PAGER", "less"), ("GIT_PAGER", "less"), ("LANG", "de_DE"),
        ].iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect();
        let env = child_env(parent.clone().into_iter(), None);
        let expected = ["DBUS_SESSION_BUS_ADDRESS", "GH_NO_UPDATE_NOTIFIER", "GH_PROMPT_DISABLED", "GIT_PAGER", "GIT_TERMINAL_PROMPT", "HOME", "LC_ALL", "NO_COLOR", "PAGER", "PATH", "USER", "XDG_RUNTIME_DIR"];
        assert_eq!(names(&env), expected);
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.to_string_lossy().into_owned());
        assert_eq!((get("LC_ALL").as_deref(), get("PAGER").as_deref(), get("GIT_PAGER").as_deref()), (Some("C"), Some("cat"), Some("cat")));
        assert_eq!((get("GIT_TERMINAL_PROMPT").as_deref(), get("GH_PROMPT_DISABLED").as_deref(), get("GH_NO_UPDATE_NOTIFIER").as_deref(), get("NO_COLOR").as_deref()), (Some("0"), Some("1"), Some("1"), Some("1")));
        assert_eq!(get("PATH").as_deref(), Some("/usr/bin"));
        let env = child_env(parent.into_iter(), Some(std::ffi::OsStr::new("/fake/bin")));
        assert_eq!(env.iter().filter(|(k, _)| k == "PATH").count(), 1);
        assert_eq!(env.iter().find(|(k, _)| k == "PATH").unwrap().1, "/fake/bin");
    }

    #[tokio::test]
    async fn a_program_sees_only_the_named_variables() {
        let dir = tempfile::tempdir().unwrap();
        kagent_core::testkit::write_program(&dir.path().join("printenv-fake"), "#!/bin/sh
/usr/bin/env
");
        let sys = Sys { home: dir.path().to_path_buf(), path: Some(dir.path().into()), timeout: Duration::from_secs(5) };
        let out = sys.run("printenv-fake", &[], None).await.unwrap();
        let seen: Vec<&str> = out.lines().filter_map(|l| l.split_once('=').map(|(k, _)| k)).collect();
        let allowed = ["HOME", "PATH", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS", "USER", "LOGNAME", "LC_ALL", "GIT_TERMINAL_PROMPT", "GH_PROMPT_DISABLED", "NO_COLOR", "GH_NO_UPDATE_NOTIFIER", "GIT_PAGER", "PAGER", "PWD", "SHLVL", "_", "OLDPWD"];
        let extra: Vec<&&str> = seen.iter().filter(|k| !allowed.contains(k)).collect();
        assert!(extra.is_empty(), "inherited from the daemon: {extra:?}");
        for fixed in ["LC_ALL=C", "GIT_TERMINAL_PROMPT=0", "GH_PROMPT_DISABLED=1", "NO_COLOR=1", "GH_NO_UPDATE_NOTIFIER=1", "GIT_PAGER=cat", "PAGER=cat"] {
            assert!(out.lines().any(|l| l == fixed), "{fixed} missing in {out}");
        }
    }
}
