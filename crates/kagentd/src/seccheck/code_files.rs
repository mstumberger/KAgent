//! The check `files` (security-checks.md section 16.4): unsafe files and settings, by the names, the mode and the lines of tracked
//! files. Each rule is one function; no code of the project and no package manager runs.

use std::collections::HashSet;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::OnceLock;

use regex::Regex;

use super::beneath::{self, Beneath};
use super::checks::{Found, NewAsset, Outcome, Report, Unread, FINDINGS_MAX};
use super::code::{self, go_on, CodeEnv, Looked, Skipped};
use super::code_tree::listed;
use crate::net::guard::clean;

pub struct Rule {
    /// What tells its finding apart from another rule's on the same file.
    pub id: &'static str,
    pub severity: &'static str,
    pub title: &'static str,
    pub caveat: &'static str,
    pub fix: &'static str,
}

const BY_NAME: &str = "Found by the file name. The file was not opened, so it may hold nothing secret.";
const BY_LINE: &str = "Found by one line of the file. Whether that file is used like this was not looked at.";

pub const KEY_TRACKED: Rule = Rule { id: "", severity: "medium", title: "a key or secrets file is tracked in git", caveat: BY_NAME, fix: "Take it out of git, keep it out with .gitignore, and change the key or password it holds: the history keeps the old one." };
pub const KEY_OPEN: Rule = Rule { id: "mode", severity: "low", title: "a key file can be read by other users of this computer", caveat: "Read from the file's mode. Whether another user can reach the folder was not looked at.", fix: "Run chmod 600 on the file." };
pub const CONFLICT: Rule = Rule { id: "conflict", severity: "medium", title: "conflict markers in .gitignore", caveat: BY_LINE, fix: "Resolve the conflict: while the markers are there, what .gitignore keeps out may not be what you meant." };
pub const UNPINNED: Rule = Rule { id: "image", severity: "low", title: "a container image with no fixed version", caveat: BY_LINE, fix: "Name a version tag or a digest, so a build does not silently take another image." };
pub const SOCKET: Rule = Rule { id: "socket", severity: "high", title: "the docker socket is handed to a container", caveat: BY_LINE, fix: "Take the mount out: whoever controls that container controls this whole machine." };
pub const PRIVILEGED: Rule = Rule { id: "privileged", severity: "high", title: "a container runs privileged", caveat: BY_LINE, fix: "Take out privileged: true and give only the capabilities it needs." };
pub const DEBUG: Rule = Rule { id: "debug", severity: "medium", title: "debug is on in a production setting", caveat: BY_LINE, fix: "Turn debug off in production: error pages show code and settings to anyone." };
pub const ANY_HOST: Rule = Rule { id: "hosts", severity: "medium", title: "every host name is allowed", caveat: BY_LINE, fix: "List the host names the site answers for." };
pub const EVERY_PROXY: Rule = Rule { id: "proxy", severity: "low", title: "every proxy is trusted", caveat: BY_LINE, fix: "Name the proxies that are yours: else anyone can claim another address." };
pub const ANY_ORIGIN: Rule = Rule { id: "cors", severity: "medium", title: "any website may call with the user's credentials", caveat: "Found by two lines of one file. Whether both apply to the same requests was not looked at.", fix: "List the origins that may call, or stop allowing credentials." };

/// A tracked file whose name says it holds a key or secrets.
pub fn secret_name(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let lower = name.to_ascii_lowercase();
    [".env", "id_rsa", "id_ed25519", "serviceAccountKey.json"].contains(&name) || [".pem", ".jks", ".p12"].iter().any(|e| lower.ends_with(e))
}

/// A key file (not `.env`) that group or others can read.
pub fn key_file_open(path: &str, mode: u32) -> bool {
    secret_name(path) && path.rsplit('/').next() != Some(".env") && mode & 0o044 != 0
}

fn base(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase()
}

/// The lines that are no comment, with their numbers.
fn lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines().enumerate().map(|(i, l)| (i + 1, l.trim())).filter(|(_, l)| !["#", "//", "*", ";", "<!--", "/*"].iter().any(|c| l.starts_with(c)))
}

fn first_line(text: &str, hit: impl Fn(&str) -> bool) -> Option<usize> {
    lines(text).find(|(_, l)| hit(l)).map(|(n, _)| n)
}

fn compose(name: &str) -> bool {
    (name.starts_with("docker-compose") || name.starts_with("compose")) && (name.ends_with(".yml") || name.ends_with(".yaml"))
}

fn dockerfile(name: &str) -> bool {
    name == "dockerfile" || name.starts_with("dockerfile.") || name.ends_with(".dockerfile")
}

pub fn conflict_markers(path: &str, text: &str) -> Option<usize> {
    (base(path) == ".gitignore").then(|| first_line(text, |l| l.starts_with("<<<<<<< ") || l.starts_with(">>>>>>> ")))?
}

/// A digest or a variable is taken as fixed; else there is a tag, and it is not `latest`.
fn pinned(image: &str) -> bool {
    image.contains('@') || image.contains('$') || image.rsplit('/').next().and_then(|last| last.split_once(':')).is_some_and(|(_, tag)| tag != "latest")
}

pub fn unpinned_image(path: &str, text: &str) -> Option<usize> {
    let name = base(path);
    if compose(&name) {
        return first_line(text, |l| {
            l.strip_prefix("image:").map(|v| v.split('#').next().unwrap_or_default().trim().trim_matches(['"', '\''])).is_some_and(|v| !v.is_empty() && !pinned(v))
        });
    }
    if !dockerfile(&name) {
        return None;
    }
    // A set: a hostile file names tens of thousands of stages.
    let mut stages: HashSet<String> = HashSet::new();
    for (n, line) in lines(text) {
        let mut words = line.split_whitespace();
        if !words.next().is_some_and(|w| w.eq_ignore_ascii_case("from")) {
            continue;
        }
        let mut words = words.filter(|w| !w.starts_with("--"));
        let Some(image) = words.next() else { continue };
        let known = image == "scratch" || stages.contains(&image.to_ascii_lowercase());
        if words.next().is_some_and(|w| w.eq_ignore_ascii_case("as")) {
            stages.extend(words.next().map(str::to_ascii_lowercase));
        }
        if !known && !pinned(image) {
            return Some(n);
        }
    }
    None
}

pub fn docker_socket(path: &str, text: &str) -> Option<usize> {
    compose(&base(path)).then(|| first_line(text, |l| l.contains("/var/run/docker.sock")))?
}

pub fn privileged(path: &str, text: &str) -> Option<usize> {
    compose(&base(path)).then(|| first_line(text, |l| l.strip_prefix("privileged:").is_some_and(|v| v.split('#').next().unwrap_or_default().trim().trim_matches(['"', '\'']) == "true")))?
}

struct Patterns {
    debug: Regex,
    hosts: Regex,
    proxy: Regex,
    origin: Regex,
    credentials: Regex,
}

fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| {
        let re = |p: &str| Regex::new(p).expect("a fixed pattern");
        Patterns {
            debug: re(r#"(?i)^["']?debug["']?\s*[:=]\s*true\b"#),
            hosts: re(r#"^ALLOWED_HOSTS\s*=\s*\[[^\]#]*["']\*["']"#),
            proxy: re(r#"(?i)(["']trust proxy["']\s*,\s*true\b|\btrust[ _]?proxy["']?\s*[:=]\s*true\b)"#),
            origin: re(r#"(?i)(access-control-allow-origin["']?\s*[,:=]?\s*["']?\*|\borigins?["']?\s*[:=]\s*\[?\s*["']\*["']|allow_origins\s*=\s*\[\s*["']\*["']|cors_allow_all_origins\s*=\s*true|cors_origin_allow_all\s*=\s*true)"#),
            credentials: re(r#"(?i)(access-control-allow-credentials["']?\s*[,:=]?\s*["']?true|\bcredentials["']?\s*[:=]\s*true|allow_credentials\s*[:=]\s*true|supports_credentials\s*[:=]\s*true)"#),
        }
    })
}

/// Prose says things that settings do.
fn prose(name: &str) -> bool {
    [".md", ".txt", ".rst"].iter().any(|e| name.ends_with(e))
}

pub fn debug_in_production(path: &str, text: &str) -> Option<usize> {
    let name = base(path);
    let production = name.split(['.', '_', '-']).any(|p| p == "prod" || p == "production");
    (production && !prose(&name)).then(|| first_line(text, |l| patterns().debug.is_match(l)))?
}

pub fn any_host(path: &str, text: &str) -> Option<usize> {
    (!prose(&base(path))).then(|| first_line(text, |l| patterns().hosts.is_match(l)))?
}

pub fn every_proxy(path: &str, text: &str) -> Option<usize> {
    (!prose(&base(path))).then(|| first_line(text, |l| patterns().proxy.is_match(l)))?
}

pub fn any_origin_with_credentials(path: &str, text: &str) -> Option<usize> {
    if prose(&base(path)) || first_line(text, |l| patterns().credentials.is_match(l)).is_none() {
        return None;
    }
    first_line(text, |l| patterns().origin.is_match(l))
}

type ByLine = fn(&str, &str) -> Option<usize>;

/// The rules that read lines.
pub const RULES: [(Rule, ByLine); 8] = [
    (CONFLICT, conflict_markers),
    (UNPINNED, unpinned_image),
    (SOCKET, docker_socket),
    (PRIVILEGED, privileged),
    (DEBUG, debug_in_production),
    (ANY_HOST, any_host),
    (EVERY_PROXY, every_proxy),
    (ANY_ORIGIN, any_origin_with_credentials),
];

/// One rule hit: the path as git gives it, the line for a rule that read one.
struct Hit {
    path: Vec<u8>,
    rule: &'static Rule,
    line: Option<usize>,
}

/// The hits, the counts, and the names that are tracked but are no file to open: of those the mode was not looked at either.
type Read = (Vec<Hit>, Skipped, Vec<Vec<u8>>);

fn read(dir: &Path, names: &[Vec<u8>], env: &CodeEnv, stop: &AtomicBool) -> Result<Read, &'static str> {
    let (mut hits, mut skipped, mut unopened) = (Vec::new(), Skipped::default(), Vec::new());
    let folder = Beneath::open(dir)?;
    for name in names {
        go_on(stop)?;
        let shown = String::from_utf8_lossy(name);
        let opened = folder.file(name);
        // The name alone is enough for the first; the mode is that of the very file that was opened.
        if secret_name(&shown) {
            hits.push(Hit { path: name.clone(), rule: &KEY_TRACKED, line: None });
            if opened.as_ref().is_ok_and(|(_, m)| key_file_open(&shown, m.permissions().mode())) {
                hits.push(Hit { path: name.clone(), rule: &KEY_OPEN, line: None });
            }
        }
        match opened.map_or_else(|what| what, |file| beneath::text(file, env.limits.file)) {
            Looked::Text(text) => {
                skipped.read += 1;
                hits.extend(RULES.iter().filter_map(|(rule, found)| found(&shown, &text).map(|line| Hit { path: name.clone(), rule, line: Some(line) })));
            }
            Looked::Binary => {
                skipped.binary += 1;
                skipped.unread.push(name.clone());
            }
            Looked::Large => {
                skipped.large += 1;
                skipped.unread.push(name.clone());
            }
            Looked::NotAFile => {
                skipped.not_files += 1;
                skipped.unread.push(name.clone());
                unopened.push(name.clone());
            }
            Looked::Gone => {
                skipped.gone += 1;
                skipped.unread.push(name.clone());
                unopened.push(name.clone());
            }
            Looked::Unreadable => return Err("a tracked file could not be read"),
        }
        if hits.len() > FINDINGS_MAX {
            break;
        }
    }
    Ok((hits, skipped, unopened))
}

fn found(hit: &Hit) -> Found {
    let path = clean::line(&String::from_utf8_lossy(&hit.path), 300);
    let place = hit.line.map_or_else(|| path.clone(), |n| format!("{path}:{n}"));
    let raw = match hit.rule.id {
        "" => hit.path.clone(),
        id => [hit.path.as_slice(), id.as_bytes()].join(&0),
    };
    let r = hit.rule;
    Found { severity: r.severity, title: r.title, evidence: place.clone(), place, raw, caveat: r.caveat, fix: r.fix, asset: "file" }
}

pub async fn files(dir: &Path, env: &CodeEnv) -> Report {
    let names = match listed(dir, env).await {
        Ok(n) => n,
        Err(outcome) => return Report::ended(outcome),
    };
    let (folder, env) = (dir.to_path_buf(), env.clone());
    let (hits, skipped, unopened) = match code::blocking(move |stop| read(&folder, &names, &env, stop)).await {
        Ok(x) => x,
        Err(outcome) => return Report::ended(outcome),
    };
    if hits.len() > FINDINGS_MAX {
        // The count stops one over the limit.
        return Report::ended(Outcome::Failed(format!("too many findings: {}", hits.len())));
    }
    let repo = dir.to_string_lossy().to_string();
    let mut report = Report::ended(Outcome::Ran);
    report.note = Some(skipped.note());
    // The rules that read lines, and the mode of a name with no file to open. The name itself was looked at.
    let of = |path: &[u8], rule: &Rule| Unread::Finding([path, rule.id.as_bytes()].join(&0));
    report.unread = skipped.unread.iter().flat_map(|path| RULES.iter().map(move |(rule, _)| of(path, rule))).chain(unopened.iter().map(|path| of(path, &KEY_OPEN))).collect();
    report.assets.push(NewAsset { kind: "repo", value: repo.clone(), raw: None, parent: None, in_scope: true });
    for hit in &hits {
        let value = String::from_utf8_lossy(&hit.path).into_owned();
        report.assets.push(NewAsset { kind: "file", value, raw: Some(hit.path.clone()), parent: Some(("repo", repo.clone())), in_scope: true });
    }
    report.found = hits.iter().map(found).collect();
    report
}
