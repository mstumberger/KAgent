//! The names of the push step (workflows.md sections 30.3 and 30.5, security work): the setting `workflows.push`, the branch KAgent
//! makes from ids, the reference-name rules of `git check-ref-format` in code, the protected branches, the remote's name and its URL.
//! Nothing here comes from a model, a worker or a definition's free text: a name is made, or a given one is checked and refused.

use serde::{Deserialize, Serialize};

/// The branches no push ever reaches, whatever the setting says: the owner's list adds to these, never removes one.
pub const BUILT_IN_PROTECTED: [&str; 5] = ["main", "master", "develop", "release/*", "trunk"];
pub const DEFAULT_PREFIX: &str = "kagent/";
pub const DEFAULT_REMOTE: &str = "origin";
const MAX_PATTERNS: usize = 20;

/// `settings.workflows.push` (config.md section 17): off by default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct PushPolicy {
    pub enabled: bool,
    pub prefix: String,
    /// Added to `BUILT_IN_PROTECTED`.
    pub protected: Vec<String>,
}

impl Default for PushPolicy {
    fn default() -> Self {
        Self { enabled: false, prefix: DEFAULT_PREFIX.into(), protected: Vec::new() }
    }
}

impl PushPolicy {
    /// The rules of section 30.3, each message naming the key.
    pub fn validate(&self) -> Result<(), String> {
        let p = &self.prefix;
        if p.is_empty() || p.len() > 40 || !p.ends_with('/') {
            return Err(format!("push.prefix: 1 to 40 characters ending with '/', not '{}'", shown(p)));
        }
        if let Some(why) = ref_problem(&format!("{p}x"), false) {
            return Err(format!("push.prefix: {why}"));
        }
        if self.protected.len() > MAX_PATTERNS {
            return Err(format!("push.protected: at most {MAX_PATTERNS} patterns, not {}", self.protected.len()));
        }
        for (i, pat) in self.protected.iter().enumerate() {
            if pat.len() > 100 {
                return Err(format!("push.protected[{i}]: at most 100 characters"));
            }
            if let Some(why) = ref_problem(pat, true) {
                return Err(format!("push.protected[{i}]: {why}"));
            }
        }
        Ok(())
    }

    /// Every protected pattern: the built-in ones, then the owner's.
    pub fn patterns(&self) -> Vec<String> {
        BUILT_IN_PROTECTED.iter().map(|s| s.to_string()).chain(self.protected.iter().cloned()).collect()
    }
}

/// A name as it may be shown in a message: printable ASCII only, cut.
fn shown(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_graphic() || c == ' ' { c } else { '?' }).take(60).collect()
}

/// Why `name` is not a branch name by the rules of `git check-ref-format` (section 30.5), or `None`. With `glob`, `*` is allowed.
pub fn ref_problem(name: &str, glob: bool) -> Option<String> {
    let bad = |why: &str| Some(format!("'{}' is not a branch name KAgent pushes: {why}", shown(name)));
    if name.is_empty() || name.len() > 200 {
        return bad("1 to 200 characters");
    }
    if let Some(c) = name.chars().find(|c| !c.is_ascii() || c.is_ascii_control()) {
        return bad(&format!("it holds the character U+{:04X}", c as u32));
    }
    if let Some(c) = name.chars().find(|c| matches!(c, ' ' | '~' | '^' | ':' | '?' | '[' | '\\') || (*c == '*' && !glob)) {
        return bad(&format!("it holds '{c}'"));
    }
    if name.starts_with('-') {
        return bad("it starts with '-'");
    }
    if name == "HEAD" || name == "@" || name.starts_with("refs/") {
        return bad("HEAD and full references are not branch names");
    }
    if name.contains("..") || name.contains("@{") || name.contains("//") {
        return bad("it holds '..', '@{' or '//'");
    }
    if name.starts_with('/') || name.ends_with('/') || name.ends_with('.') {
        return bad("it starts or ends with '/', or ends with '.'");
    }
    if name.split('/').any(|c| c.is_empty() || c.starts_with('.') || c.ends_with(".lock")) {
        return bad("a part of it starts with '.' or ends with '.lock'");
    }
    None
}

/// The branch KAgent pushes for task `n` of `run`: `<prefix><run>/t<N>`, made from ids only.
pub fn destination(prefix: &str, run: &str, n: u32) -> Result<String, String> {
    let ok_run = run.strip_prefix("run_").is_some_and(|h| !h.is_empty() && h.len() <= 32 && h.bytes().all(|b| b.is_ascii_alphanumeric()));
    if !ok_run || n == 0 {
        return Err("the run's id or the task's position is not one KAgent made".into());
    }
    let name = format!("{prefix}{run}/t{n}");
    match ref_problem(&name, false) {
        Some(why) => Err(why),
        None => Ok(name),
    }
}

/// Whether `pattern` (a branch name, `*` = any run of characters but `/`) matches the whole of `name`.
pub fn matches(pattern: &str, name: &str) -> bool {
    fn go(p: &[u8], n: &[u8]) -> bool {
        match p.split_first() {
            None => n.is_empty(),
            Some((b'*', rest)) => (0..=n.len()).take_while(|&i| i == 0 || n[i - 1] != b'/').any(|i| go(rest, &n[i..])),
            Some((c, rest)) => n.first() == Some(c) && go(rest, &n[1..]),
        }
    }
    go(pattern.as_bytes(), name.as_bytes())
}

/// Why pushing to `branch` is refused (the remote's default branch, or a protected pattern), or `None`.
pub fn protected_problem(policy: &PushPolicy, branch: &str, default_branch: Option<&str>) -> Option<String> {
    if default_branch.is_some_and(|d| d == branch) {
        return Some(format!("{branch} is the remote's default branch: KAgent never pushes to it"));
    }
    policy.patterns().iter().find(|p| matches(p, branch)).map(|p| format!("{branch} is a protected branch ({p}): KAgent never pushes to it"))
}

/// Why `name` is not a remote's name (section 30.5): letters, digits, `.`, `_`, `-`, 1 to 64, not starting with `-` or `.`.
pub fn remote_problem(name: &str) -> Option<String> {
    let ok = !name.is_empty() && name.len() <= 64 && !name.starts_with(['-', '.']) && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) && !name.contains("..");
    (!ok).then(|| format!("remote: '{}' is not the name of a remote (letters, digits, '.', '_', '-'; no URL, no path)", shown(name)))
}

/// A push URL KAgent accepts, without anything of its user part: what the card shows and what the approval is bound to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanUrl {
    /// `https` or `ssh`.
    pub scheme: &'static str,
    pub host: String,
    pub path: String,
}

impl CleanUrl {
    /// `host/path`, as shown.
    pub fn shown(&self) -> String {
        format!("{}/{}", self.host, self.path.trim_start_matches('/'))
    }
}

/// Check a push URL (section 30.5): https, ssh or the scp form; no password, no user in https, no helper, no local path. The error never
/// holds the URL's user part.
pub fn check_url(url: &str) -> Result<CleanUrl, String> {
    let url = url.trim();
    let refuse = |why: &str| Err(format!("the remote's URL is refused: {why}"));
    if url.is_empty() || url.len() > 2000 || url.chars().any(|c| c.is_control() || c.is_whitespace() || !c.is_ascii()) {
        return refuse("it is empty, too long, or holds spaces, control or non-ASCII characters");
    }
    let (scheme, rest) = if let Some(r) = url.strip_prefix("https://") {
        ("https", r)
    } else if let Some(r) = url.strip_prefix("ssh://") {
        ("ssh", r)
    } else if url.contains("://") || url.contains("::") {
        return refuse("only https:// and ssh:// remotes are pushed to (not http, git, file, ext or a transport helper)");
    } else if url.starts_with(['/', '.', '~', '-']) || !url.contains(':') {
        return refuse("it is a local path");
    } else {
        // scp form `[user@]host:path`: the part before the first ':' must not hold a '/'.
        let (hostpart, path) = url.split_once(':').unwrap_or((url, ""));
        if hostpart.contains('/') || path.is_empty() {
            return refuse("it is a local path");
        }
        let host = hostpart.rsplit_once('@').map_or(hostpart, |(_, h)| h);
        if hostpart.rsplit_once('@').is_some_and(|(u, _)| u.is_empty() || !u.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))) {
            return refuse("its ssh login is not a plain name");
        }
        // A password cannot occur here: the first ':' ends the host, so any user part is a plain ssh user.
        return finish("ssh", host, path);
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    if authority.contains('@') {
        let user = authority.rsplit_once('@').map(|(u, _)| u).unwrap_or("");
        if scheme == "https" || user.contains(':') {
            return Err("the remote URL holds credentials: KAgent does not push there".into());
        }
        // ssh takes a user that starts with '-' as an option.
        if user.is_empty() || user.starts_with('-') || !user.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) {
            return refuse("its ssh login is not a plain name");
        }
    }
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    finish(scheme, host, path)
}

fn finish(scheme: &'static str, host: &str, path: &str) -> Result<CleanUrl, String> {
    let host_ok = !host.is_empty() && host.len() <= 255 && !host.starts_with('-') && host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'));
    if !host_ok {
        return Err("the remote's URL is refused: its host is not a host name".into());
    }
    if path.trim_matches('/').is_empty() || path.contains("..") || path.contains('?') || path.contains('#') || path.contains('%') || path.contains('@') {
        return Err("the remote's URL is refused: its path is empty or holds '..', '?', '#', '%' or '@'".into());
    }
    Ok(CleanUrl { scheme, host: host.to_string(), path: path.to_string() })
}

#[cfg(test)]
#[path = "push_names_tests.rs"]
mod tests;
