//! Who the owner is, replaced by value in an export (workflows.md section 33.4, security work): the host name, git's name and email, and
//! the login in the written forms that say it is one. A bare login stays: it can be an ordinary word.

use std::path::Path;

use kagent_core::secrets::REMOVED;
use regex::Regex;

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

    /// The rules of these values, built once for one export.
    pub fn rules(&self) -> Rules {
        let mut rules = Vec::new();
        let mut add = |pattern: String, with: &str| {
            // A pattern is built from an escaped value: one that is too long to compile is left out.
            rules.extend(Regex::new(&pattern).ok().map(|p| (p, with.to_string())));
        };
        let mut git: Vec<&String> = self.git.iter().filter(|v| v.chars().count() >= 3).collect();
        git.sort_by_key(|v| std::cmp::Reverse(v.len()));
        for value in git {
            add(regex::escape(value), REMOVED);
        }
        if let Some(login) = self.login.as_deref().filter(|l| !l.is_empty()) {
            let login = regex::escape(login);
            add(format!(r"\b{login}@[A-Za-z0-9._-]+"), REMOVED);
            add(format!(r"-home-{login}-"), &format!("-home-{REMOVED}-"));
            add(format!(r"(?i)(%2Fhome%2F){login}\b"), &format!("${{1}}{REMOVED}"));
            // The owner and group columns of `ls -l`.
            let columns = r"(?m)^([-bcdlps][-rwxsStT]{9}[.+@]?[ \t]+\d+[ \t]+)";
            add(format!(r"{columns}{login}([ \t]+){login}([ \t])"), &format!("${{1}}{REMOVED}${{2}}{REMOVED}${{3}}"));
            add(format!(r"{columns}{login}([ \t])"), &format!("${{1}}{REMOVED}${{2}}"));
        }
        if let Some(host) = self.host.as_deref().filter(|h| h.len() >= 3) {
            add(format!(r"(?i)\b{}\b", regex::escape(host)), REMOVED);
        }
        Rules(rules)
    }
}

/// The identity of one export, ready to be taken out of its texts.
#[derive(Default)]
pub struct Rules(Vec<(Regex, String)>);

impl Rules {
    /// `text` without them.
    pub fn without(&self, text: &str) -> String {
        let mut out = text.to_string();
        for (pattern, with) in &self.0 {
            if pattern.is_match(&out) {
                out = pattern.replace_all(&out, with.as_str()).into_owned();
            }
        }
        out
    }
}

/// Where a value is read: the global one from the root folder, so that a project whose `.git` looks wrong does not lose it.
fn folder_of<'a>(project: &'a Path, scope: Option<&str>) -> &'a Path {
    if scope.is_none() && project.is_dir() {
        project
    } else {
        Path::new("/")
    }
}

/// Read the one hardened way (`gitsafe`, workflows.md section 29.9); a project that is gone is read from the root folder.
fn git_config(project: &Path, scope: Option<&str>, key: &str) -> Option<String> {
    let dir = folder_of(project, scope);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_global_value_is_read_from_the_root_folder() {
        let project = tempfile::tempdir().unwrap();
        assert_eq!(folder_of(project.path(), Some("--global")), Path::new("/"));
        assert_eq!(folder_of(project.path(), None), project.path());
    }
}
