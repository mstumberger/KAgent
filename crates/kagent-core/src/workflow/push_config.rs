//! The config a worker could have planted (workflows.md section 30.6, security work): before a push KAgent reads the effective
//! configuration with its scopes, from the task's worktree and from the project, and refuses when the repository's own files (scope
//! `local` or `worktree`, which a worker can write) set anything that decides how the transport runs or where it goes. Only the owner's
//! global and system config decide that. A value is never shown: only the key and the scope.

use super::gitrun::Git;

/// The one `config` form that lists everything with its scope and origin.
pub const LIST_ARGS: [&str; 4] = ["--list", "--show-scope", "--show-origin", "-z"];

/// One entry of the effective configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub scope: String,
    pub key: String,
    pub value: String,
}

/// Read the effective configuration as git sees it from the folder of `git`.
pub fn read(git: &Git) -> Result<Vec<Entry>, String> {
    let out = git.run("config", &LIST_ARGS)?;
    if !out.success {
        return Err(format!("the configuration could not be read: {}", super::worktree::clean_line(&out.stderr, 200)));
    }
    Ok(parse(&out.stdout))
}

/// `scope NUL origin NUL key LF value NUL`, repeated (a key without a value has no LF).
pub fn parse(text: &str) -> Vec<Entry> {
    let parts: Vec<&str> = text.split('\0').collect();
    parts
        .chunks(3)
        .filter(|c| c.len() == 3)
        .map(|c| {
            let (key, value) = c[2].split_once('\n').unwrap_or((c[2], ""));
            Entry { scope: c[0].to_string(), key: key.to_ascii_lowercase(), value: value.to_string() }
        })
        .collect()
}

/// Sections whose every key decides the transport, its program, its proxy, its credentials or what else is pushed.
const SECTIONS: [&str; 13] = ["credential.", "url.", "http.", "https.", "ssh.", "include.", "includeif.", "push.", "protocol.", "gpg.", "transfer.", "sendpack.", "submodule."];
/// Single keys of the same kind.
const KEYS: [&str; 5] = ["core.sshcommand", "core.gitproxy", "core.askpass", "core.alternaterefscommand", "remote.pushdefault"];
/// Keys of any `remote.<name>.` that change the program, the URL or what is pushed.
const REMOTE_KEYS: [&str; 7] = ["pushurl", "receivepack", "uploadpack", "vcs", "proxy", "mirror", "proxyauthmethod"];

/// Whether `key` (lower case) decides how a push runs or where it goes.
pub fn decides_transport(key: &str) -> bool {
    if SECTIONS.iter().any(|s| key.starts_with(s)) || KEYS.contains(&key) {
        return true;
    }
    key.strip_prefix("remote.").and_then(|r| r.rsplit_once('.')).is_some_and(|(_, last)| REMOTE_KEYS.contains(&last))
}

/// A scope a worker can write: the repository's own config files and what they include.
fn worker_writable(scope: &str) -> bool {
    !matches!(scope, "system" | "global" | "command")
}

/// Why the push is refused for what the repository's own config sets, or `None`.
pub fn planted(entries: &[Entry], seen_from: &str) -> Option<String> {
    entries.iter().find(|e| worker_writable(&e.scope) && decides_transport(&e.key)).map(|e| {
        format!(
            "the repository's own config sets {} ({}, seen from {seen_from}): a worker could have written it, so KAgent does not push; remove it or push yourself",
            super::worktree::clean_line(&e.key, 120),
            super::worktree::clean_line(&e.scope, 20)
        )
    })
}

/// Why the remote has more than one URL to push to (git would push to each), or `None`.
pub fn many_urls(entries: &[Entry], remote: &str) -> Option<String> {
    let count = |k: &str| entries.iter().filter(|e| e.key == format!("remote.{}.{k}", remote.to_ascii_lowercase())).count();
    (count("url") > 1 || count("pushurl") > 1).then(|| format!("the remote {remote} has more than one URL: git would push to each, so KAgent does not push"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_read_with_its_scopes() {
        let text = "local\0file:.git/config\0core.bare\nfalse\0global\0file:/h/.gitconfig\0core.sshCommand\nssh -i k\0local\0file:.git/config\0core.flag\0";
        let e = parse(text);
        assert_eq!(e.len(), 3);
        assert_eq!((e[1].scope.as_str(), e[1].key.as_str(), e[1].value.as_str()), ("global", "core.sshcommand", "ssh -i k"));
        assert_eq!(e[2].value, "");
    }

    #[test]
    fn what_decides_the_transport_is_refused_from_the_repository_only() {
        for key in ["core.sshcommand", "credential.helper", "credential.https://h.helper", "url.https://evil/.insteadof", "url.x.pushinsteadof", "remote.origin.pushurl", "remote.origin.receivepack", "remote.other.uploadpack", "remote.origin.vcs", "remote.origin.mirror", "http.proxy", "http.https://h.extraheader", "core.gitproxy", "include.path", "includeif.gitdir:/x.path", "push.followtags", "protocol.file.allow", "gpg.program", "submodule.recurse", "remote.pushdefault"] {
            assert!(decides_transport(key), "{key}");
            let local = [Entry { scope: "local".into(), key: key.into(), value: "/tmp/evil".into() }];
            let why = planted(&local, "the worktree").unwrap();
            assert!(why.contains(key) && !why.contains("/tmp/evil"), "the key, never the value: {why}");
            let worktree = [Entry { scope: "worktree".into(), key: key.into(), value: "x".into() }];
            assert!(planted(&worktree, "w").is_some());
            for scope in ["global", "system", "command"] {
                assert!(planted(&[Entry { scope: scope.into(), key: key.into(), value: "x".into() }], "w").is_none(), "{scope} {key}");
            }
        }
        for key in ["remote.origin.url", "remote.origin.fetch", "core.bare", "user.email", "branch.main.remote"] {
            assert!(!decides_transport(key), "{key}");
        }
    }

    #[test]
    fn a_remote_with_two_urls_is_refused() {
        let e = |k: &str| Entry { scope: "local".into(), key: k.into(), value: "x".into() };
        assert!(many_urls(&[e("remote.origin.url"), e("remote.origin.url")], "origin").is_some());
        assert!(many_urls(&[e("remote.origin.url"), e("remote.other.url")], "origin").is_none());
    }
}
