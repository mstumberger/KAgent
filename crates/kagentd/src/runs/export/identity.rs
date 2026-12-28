//! Who the owner is, replaced by value in an export (workflows.md section 33.4, security work): the host name, git's name and email, and
//! the login in the written forms that say it is one. A bare login stays: it can be an ordinary word.

use std::path::Path;

use kagent_core::secrets::REMOVED;
use regex::{Captures, Regex};

#[derive(Default, Clone)]
pub struct Identity {
    pub host: Option<String>,
    pub login: Option<String>,
    /// git's `user.name` and `user.email`.
    pub git: Vec<String>,
}

impl Identity {
    /// Read at the export; `project` says whose git configuration counts. git is run without a shell; a value that is not set is not there.
    pub fn read(project: &Path) -> Self {
        let host = std::fs::read_to_string("/proc/sys/kernel/hostname").ok().map(|h| h.trim().to_string()).filter(|h| h != "localhost");
        let login = dirs::home_dir().and_then(|h| h.file_name().map(|n| n.to_string_lossy().into_owned()));
        let mut git = Vec::new();
        for key in ["user.name", "user.email"] {
            // The project's own value and the owner's global one may differ: both count.
            for scope in [None, Some("--global")] {
                git.extend(git_config(project, scope, key).filter(|v| !git.contains(v)));
            }
        }
        Self { host, login, git }
    }

    /// `text` without them.
    pub fn without(&self, text: &str) -> String {
        let mut out = text.to_string();
        let mut git: Vec<&String> = self.git.iter().filter(|v| v.chars().count() >= 3).collect();
        git.sort_by_key(|v| std::cmp::Reverse(v.len()));
        for value in git {
            out = out.replace(value.as_str(), REMOVED);
        }
        if let Some(login) = self.login.as_deref().filter(|l| !l.is_empty()) {
            let login = regex::escape(login);
            out = replaced(&out, &format!(r"\b{login}@[A-Za-z0-9._-]+"), |_| REMOVED.into());
            out = replaced(&out, &format!(r"-home-{login}-"), |_| format!("-home-{REMOVED}-"));
            out = replaced(&out, &format!(r"(?i)(%2Fhome%2F){login}\b"), |c| format!("{}{REMOVED}", &c[1]));
            // The owner and group columns of `ls -l`.
            let listing = format!(r"(?m)^([-bcdlps][-rwxsStT]{{9}}[.+@]?[ \t]+\d+[ \t]+){login}(?:([ \t]+){login})?([ \t])");
            out = replaced(&out, &listing, |c| {
                let group = c.get(2).map_or_else(String::new, |gap| format!("{}{REMOVED}", gap.as_str()));
                format!("{}{REMOVED}{group}{}", &c[1], &c[3])
            });
        }
        if let Some(host) = self.host.as_deref().filter(|h| h.len() >= 3) {
            out = replaced(&out, &format!(r"(?i)\b{}\b", regex::escape(host)), |_| REMOVED.into());
        }
        out
    }
}

fn replaced(text: &str, pattern: &str, with: impl Fn(&Captures) -> String) -> String {
    // The pattern is built from an escaped value: one that is too long to compile leaves the text as it is.
    Regex::new(pattern).map_or_else(|_| text.to_string(), |p| p.replace_all(text, |c: &Captures| with(c)).into_owned())
}

/// Read the one hardened way (`gitsafe`, workflows.md section 29.9); a project that is gone is read from the root folder.
fn git_config(project: &Path, scope: Option<&str>, key: &str) -> Option<String> {
    let dir = if project.is_dir() { project } else { Path::new("/") };
    let args: Vec<&str> = scope.into_iter().chain(["--get", key]).collect();
    let mut git = kagent_core::gitsafe::command(dir, "config", &args).ok()?;
    let out = git.stdin(std::process::Stdio::null()).output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|v| !v.is_empty())
}

/// A git address without its account: the user part and the first folder of the path.
pub fn without_account(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").map_or(("", url), |(s, r)| (s, r));
    // `user@host:owner/repo` has a `:` where a URL has its first `/`.
    let split = if scheme.is_empty() { ':' } else { '/' };
    let Some((authority, path)) = rest.split_once(split) else { return url.to_string() };
    let authority = authority.rsplit_once('@').map_or_else(|| authority.to_string(), |(_, host)| format!("{REMOVED}@{host}"));
    let path = path.split_once('/').map_or_else(|| path.to_string(), |(_, repo)| format!("{REMOVED}/{repo}"));
    let scheme = if scheme.is_empty() { String::new() } else { format!("{scheme}://") };
    format!("{scheme}{authority}{split}{path}")
}
