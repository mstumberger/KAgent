//! The protection of KAgent's own configuration (hooks.md section 5) and of its
//! credentials (token-guard.md). Hooks live in `settings.json` and run with the owner's
//! privileges, so the agent must not write them, nor the files that hold its other rules,
//! without a card. The agent never reads the API token nor a secret file: with the token
//! it could call the daemon's own API. Both go through the engine's `destructive` gate:
//! it asks in every mode (`full` control lets `always_ask` through, the finding of S27)
//! and is never remembered.

use std::path::{Component, Path, PathBuf};

/// The files a call may not change without a card, the folder of the profiles, and the
/// files that hold a credential.
struct Protected {
    files: Vec<PathBuf>,
    /// `<config>/memory`: the memory files; a model that could write there could lift the hold of an imported file (change `reviewed` or `source`) or plant a memory of the owner's (memory.md section 11.1); the memory tools write through the daemon, not through the file tools, and READS of the folder stay as they are. `<config>/agents`, `<config>/workflows` and `<config>/coders`: every file in them is a profile or a recipe the agent runs with (workflows.md section 12.1). `<data>/runs`: the daemon's record of every workflow run (`run.json` with its pins, the plan, the long messages); a run's worktree is in the project, never here (workflows.md section 28.5). `<data>/sessions`: the conversations, whose record holds the project its rule follows (routes.md section 12.12.4).
    folders: Vec<PathBuf>,
    /// The API token, and the secret files of the features that have a file fallback.
    credentials: Vec<PathBuf>,
    /// `<data>`: the sealed files of the audit log (`audit.<time>.jsonl`, footprint.md section 7.5) are the audit log too.
    data: PathBuf,
    /// `<config>/memory`: a browser capture that waits for the owner's review there is refused to reads like a credential (memory.md
    /// section 11.1: it is held from every model, and unlike an imported file it has no original elsewhere).
    memory: PathBuf,
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into())
}

/// `<config>` and `<data>` (config.md section 1), by the rule of `kagentd/src/paths.rs`:
/// `$KAGENT_HOME` names both folders, else the XDG folders.
pub fn dirs() -> (PathBuf, PathBuf) {
    if let Some(root) = std::env::var_os("KAGENT_HOME") {
        let root = PathBuf::from(root);
        return (root.join("config"), root.join("data"));
    }
    let xdg = |name: &str, fallback: &str| {
        std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(fallback))
    };
    (xdg("XDG_CONFIG_HOME", ".config").join("kagent"), xdg("XDG_DATA_HOME", ".local/share").join("kagent"))
}

/// The login file of the Codex coding tool (coders.md section 1.3): not KAgent's credential, but it holds access tokens.
fn codex_auth() -> PathBuf {
    std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(".codex")).join("auth.json")
}

/// The folder `scripts/install.sh` puts releases in (`KAGENT_INSTALL_ROOT`, else `~/.local/lib/kagent`): the programs and web files the
/// service runs from. A write there is a program the owner starts next (docs/specs/install.md section 2).
fn install_root() -> PathBuf {
    std::env::var_os("KAGENT_INSTALL_ROOT").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(".local/lib/kagent"))
}

fn protected() -> Protected {
    let (config, data) = dirs();
    Protected {
        files: [config.join("settings.json"), config.join("telegram.json"), config.join("telegram-strangers.json"), data.join("audit.jsonl"), data.join("tasks.json"), data.join("scorecard.jsonl"), data.join("net.sqlite"), data.join("net.sqlite-wal"), data.join("net.sqlite-shm"), config.join("mcp.json"), config.join("check-approvals.json"), config.join("skill-projects.json"), config.join("allow-list.json"), config.join("allow-list-rules-backup.json"), config.join("providers.json"), config.join("projects.json"), data.join("usage.sqlite"), data.join("usage.sqlite-wal"), data.join("usage.sqlite-shm")].map(|p| lexical(&p)).to_vec(),
        folders: [config.join("agents"), config.join("memory"), config.join("workflows"), config.join("coders"), data.join("runs"), data.join("sessions"), install_root()].map(|p| lexical(&p)).to_vec(),
        credentials: [config.join("token"), config.join("router.secret"), config.join("telegram.secret"), config.join("search.secret"), config.join("calendar.json"), config.join("maps.secret"), config.join("mcp.secret"), config.join("mcp-oauth.secret"), config.join("jira.secret"), config.join("home-assistant.secret"), config.join("runs.secret"), config.join("agent-tokens.json"), config.join("projects.json"), data.join("tracker.sqlite"), data.join("tracker.sqlite-wal"), data.join("tracker.sqlite-shm"), codex_auth()].map(|p| lexical(&p)).to_vec(),
        data: lexical(&data),
        // Where the folder really is (the canonical form of a path is among its `forms`); written form while it does not exist.
        memory: std::fs::canonicalize(config.join("memory")).unwrap_or_else(|_| lexical(&config.join("memory"))),
    }
}

/// The most of a memory file read to find its frontmatter.
const FRONTMATTER_BYTES: usize = 4096;

/// Whether `path`, inside the memory folder `memory`, is a regular file whose frontmatter says `source: capture` and not `reviewed: true`:
/// a page from the browser that waits for the owner's review (memory.md section 11). Read without following a link; nothing of it is
/// kept or returned.
pub fn waiting_capture_in(memory: &Path, path: &Path) -> bool {
    use std::io::Read;
    if !path.starts_with(memory) || path.extension().is_none_or(|e| e != "md") || !std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file()) {
        return false;
    }
    let mut head = vec![0u8; FRONTMATTER_BYTES];
    let Ok(n) = std::fs::File::open(path).and_then(|mut f| f.read(&mut head)) else { return false };
    let text = String::from_utf8_lossy(&head[..n]);
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return false;
    }
    let front: Vec<&str> = lines.take_while(|l| l.trim() != "---").map(str::trim).collect();
    front.contains(&"source: capture") && !front.contains(&"reviewed: true")
}

/// The waiting captures under the memory folder `memory` (two levels: the folders of the types, memory.md section 13.1).
fn waiting_captures(memory: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(memory.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() && depth < 3 {
                stack.push((e.path(), depth + 1));
            } else if t.is_file() && waiting_capture_in(memory, &e.path()) {
                out.push(e.path());
            }
        }
    }
    out
}

/// Whether a path names a browser capture that waits for the owner's review: the file tools refuse it as they refuse a credential, and
/// a shell command that names it asks (memory.md section 11.1).
pub fn is_waiting_capture(path: &str) -> bool {
    let memory = protected().memory;
    forms(path, Path::new(".")).iter().any(|p| waiting_capture_in(&memory, p))
}

impl Protected {
    /// `path` is one of the files, or inside the folder of the profiles or of the workflows.
    fn holds(&self, path: &Path) -> bool {
        self.files.iter().any(|f| path == f) || self.folders.iter().any(|d| path.starts_with(d)) || self.sealed_audit(path)
    }

    /// `<data>/audit.<digits, T, Z>.jsonl`.
    fn sealed_audit(&self, path: &Path) -> bool {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        path.parent() == Some(self.data.as_path())
            && name.strip_prefix("audit.").and_then(|r| r.strip_suffix(".jsonl")).is_some_and(|mid| !mid.is_empty() && mid.chars().all(|c| c.is_ascii_digit() || c == 'T' || c == 'Z'))
    }

    /// `holds`, or `path` is a folder above one of them: removing it takes the file too.
    fn holds_or_above(&self, path: &Path) -> bool {
        self.holds(path) || self.files.iter().any(|f| f.starts_with(path))
    }

    /// A name with a wildcard (`settings*`, `kagent/*`) covers one of them.
    fn wildcard_covers(&self, prefix: &Path) -> bool {
        let prefix = prefix.to_string_lossy();
        self.files.iter().chain(self.folders.iter()).any(|n| n.to_string_lossy().starts_with(prefix.as_ref()))
    }

    /// `path` is one of the credential files, or a browser capture that waits for the owner's review.
    fn credential(&self, path: &Path) -> bool {
        self.credentials.iter().any(|f| path == f) || waiting_capture_in(&self.memory, path)
    }

    /// A folder in the memory folder (the folder itself too) that holds a waiting capture: `grep -r` or `cat` over it reads one.
    fn holds_waiting(&self, path: &Path) -> bool {
        path.starts_with(&self.memory) && path.is_dir() && waiting_captures(&self.memory).iter().any(|f| f.starts_with(path))
    }

    /// A name with a wildcard (`tok*`, `kagent/*`) covers one of the credentials, or a waiting capture.
    fn credential_wildcard(&self, prefix: &Path) -> bool {
        let prefix = prefix.to_string_lossy();
        self.credentials.iter().any(|n| n.to_string_lossy().starts_with(prefix.as_ref()))
            || (prefix.starts_with(self.memory.to_string_lossy().as_ref()) && waiting_captures(&self.memory).iter().any(|f| f.to_string_lossy().starts_with(prefix.as_ref())))
    }
}

/// `~`, `$HOME` and `${HOME}` expanded; the quotes, the brackets and the backticks of the
/// line taken off.
fn expand(text: &str) -> String {
    let text = text.trim_matches(|c| matches!(c, '"' | '\'' | ')' | '}' | ';' | '`' | '(')).replace('"', "");
    if text == "~" {
        return home().to_string_lossy().to_string();
    }
    let home = home().to_string_lossy().to_string();
    let text = text.replace("${HOME}", &home).replace("$HOME", &home);
    match text.strip_prefix("~/") {
        Some(rest) => Path::new(&home).join(rest).to_string_lossy().to_string(),
        None => text,
    }
}

/// `a/./b` and `a/../b` resolved without touching the disk.
fn lexical(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in p.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Where a written path points: relative to `base`. Shared with the confinement check of
/// full control (`permission/full.rs`).
pub(crate) fn resolve(text: &str, base: &Path) -> PathBuf {
    let p = PathBuf::from(expand(text));
    lexical(&if p.is_absolute() { p } else { base.join(p) })
}

/// Where a written path can point: as written, and through the links that exist now
/// (a folder linked to KAgent's config, a file linked to its settings). Shared with the
/// confinement check of full control (`permission/full.rs`).
pub(crate) fn forms(text: &str, base: &Path) -> Vec<PathBuf> {
    let written = resolve(text, base);
    let mut out = vec![written.clone()];
    if let (Some(parent), Some(name)) = (written.parent(), written.file_name()) {
        out.extend(std::fs::canonicalize(parent).ok().map(|p| p.join(name)));
    }
    out.extend(std::fs::canonicalize(&written).ok());
    out
}

/// Where a relative path of a shell command starts: the call's `cwd`, else this process's.
/// Shared with the confinement check of full control (`permission/full.rs`).
pub(crate) fn base(cwd: Option<&str>) -> PathBuf {
    cwd.map(|c| resolve(c, Path::new("."))).or_else(|| std::env::current_dir().ok()).unwrap_or_else(|| PathBuf::from("."))
}

/// Whether a name a command writes names one of the protected files, a folder of them,
/// or (with a wildcard) something that covers one.
fn hits(text: &str, base: &Path, protected: &Protected) -> bool {
    if let Some(i) = text.find(['*', '?']) {
        return protected.wildcard_covers(&resolve(&text[..i], base));
    }
    forms(text, base).iter().any(|p| protected.holds_or_above(p))
}

/// Whether a name a command reads is one of the credential files, or (with a wildcard)
/// something that covers one.
fn credential_hits(text: &str, base: &Path, protected: &Protected) -> bool {
    if let Some(i) = text.find(['*', '?']) {
        return protected.credential_wildcard(&resolve(&text[..i], base));
    }
    forms(text, base).iter().any(|p| protected.credential(p) || protected.holds_waiting(p))
}

/// Whether a file the file tools may write is KAgent's own configuration: `settings.json`
/// (the hooks, the rules), a subagent profile, `telegram.json`, the audit log, the automations or
/// the projects of the skills (skills.md section 13).
pub fn is_protected(path: &str) -> bool {
    let protected = protected();
    forms(path, Path::new(".")).iter().any(|p| protected.holds(p))
}

/// Whether a path names one of KAgent's credential files: the API token, or the secret
/// file of a feature (token-guard.md). The file tools refuse them, in every mode.
pub fn is_credential(path: &str) -> bool {
    let protected = protected();
    forms(path, Path::new(".")).iter().any(|p| protected.credential(p))
}

/// Whether a shell command line changes one of those files (hooks.md section 5): a part
/// of it redirects into such a file (`>`, `>>`), edits it in place (`tee`, `sed -i`),
/// removes it or links to it (`rm`, `ln`), moves it or something into its place (`mv`),
/// or copies into it (`cp`). A `cd` in the line is followed, from `cwd`.
pub fn protected_command(command: &str, cwd: Option<&str>) -> bool {
    let protected = protected();
    let mut base = base(cwd);
    for part in command.split([';', '|', '&', '\n']) {
        if part_changes(part, &base, &protected) {
            return true;
        }
        if let Some(dir) = cd_target(part) {
            base = resolve(dir, &base);
        }
    }
    false
}

/// Whether a shell command line reads one of KAgent's credential files in any written form
/// (token-guard.md): as an argument, inside `$(...)` or backticks, after a `cd` of the
/// line, through a wildcard, or in the journal of the daemon, whose start line may hold
/// the token.
pub fn credential_command(command: &str, cwd: Option<&str>) -> bool {
    let protected = protected();
    let mut base = base(cwd);
    for part in command.split([';', '|', '&', '\n']) {
        if program_of(part) == "journalctl" && part.contains("kagent") {
            return true;
        }
        for word in part.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '{' | '}' | '"' | '\'' | '`')) {
            if !word.is_empty() && credential_hits(word, &base, &protected) {
                return true;
            }
        }
        if let Some(dir) = cd_target(part) {
            base = resolve(dir, &base);
        }
    }
    false
}

/// Whether a shell command goes to KAgent's own API, whose port is fixed: with the token
/// it could change the settings and the hooks, or answer an approval card (token-guard.md).
pub fn own_api(command: &str) -> bool {
    command.contains("7878")
}

/// The programs that wrap the one that changes a file.
const WRAPPERS: [&str; 7] = ["sudo", "command", "nohup", "time", "builtin", "exec", "env"];

/// The program a command runs: past variables set for the call, options of a wrapper, and
/// the wrappers. Shared with the confinement check of full control (`permission/full.rs`).
pub(crate) fn program_of(part: &str) -> &str {
    let part = part.trim_start_matches(['(', '{', '!', ' ']);
    let tokens: Vec<&str> = part.split_whitespace().collect();
    let mut i = 0;
    while let Some(t) = tokens.get(i) {
        let assignment = t.contains('=') && !t.starts_with('-') && !t.contains('/');
        if !(assignment || t.starts_with('-') || WRAPPERS.contains(t)) {
            break;
        }
        i += 1;
    }
    tokens.get(i).and_then(|t| t.rsplit('/').next()).unwrap_or("")
}

/// One command of a line (between `;`, `|`, `&&` and a new line): does it change a protected file?
fn part_changes(part: &str, base: &Path, protected: &Protected) -> bool {
    let part = part.trim_start_matches(['(', '{', '!', ' ']);
    let tokens: Vec<&str> = part.split_whitespace().flat_map(|w| split_redirects(w)).collect();
    // The program: past variables set for the call, options of a wrapper, and the wrappers.
    let mut i = 0;
    while let Some(t) = tokens.get(i) {
        let assignment = t.contains('=') && !t.starts_with('-') && !t.contains('/');
        if !(assignment || t.starts_with('-') || WRAPPERS.contains(t)) {
            break;
        }
        i += 1;
    }
    let program = tokens.get(i).and_then(|t| t.rsplit('/').next()).unwrap_or("");
    let args = &tokens[(i + 1).min(tokens.len())..];
    let any = |names: &[&str]| names.contains(&program);
    // A redirect: the file it writes to.
    if tokens.windows(2).any(|w| matches!(w[0], ">" | ">>") && hits(w[1], base, protected)) {
        return true;
    }
    let operands = || args.iter().copied().filter(|a| !a.starts_with('-'));
    let files = || operands().any(|a| hits(a, base, protected));
    let inplace = args.iter().any(|a| *a == "-i" || a.starts_with("--in-place") || (a.starts_with('-') && a.contains('i')));
    if any(&["rm", "rmdir", "tee", "ln", "truncate", "shred", "sqlite3"]) {
        // sqlite3 opens a database to change it as much as to read it (the network guard's registry in `net.sqlite`).
        files()
    } else if program == "sed" {
        inplace && files()
    } else if any(&["mv", "cp"]) {
        // What it moves or copies into: the last operand, or `-t` / `--target-directory`.
        let target = args
            .iter()
            .position(|a| *a == "-t" || *a == "--target-directory")
            .and_then(|j| args.get(j + 1))
            .copied()
            .or_else(|| args.iter().find_map(|a| a.strip_prefix("--target-directory=")));
        target.is_some_and(|t| hits(t, base, protected)) || operands().next_back().is_some_and(|a| hits(a, base, protected)) || (program == "mv" && files())
    } else {
        false
    }
}

/// `a>b` and `2>>c` are three words to the shell: the pieces up to a redirect. Shared
/// with the confinement check of full control (`permission/full.rs`).
pub(crate) fn split_redirects(word: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = word;
    while let Some(i) = rest.find('>') {
        let op = if rest[i..].starts_with(">>") { 2 } else { 1 };
        if i > 0 {
            out.push(&rest[..i]);
        }
        out.push(&rest[i..i + op]);
        rest = &rest[i + op..];
    }
    if !rest.is_empty() {
        out.push(rest);
    }
    out
}

/// `cd` at the start of a command: the folder it names, or the home folder when alone.
/// Shared with the confinement check of full control (`permission/full.rs`).
pub(crate) fn cd_target(part: &str) -> Option<&str> {
    let part = part.trim_start_matches(['(', '{', '!', ' ']);
    if part == "cd" {
        return Some("~");
    }
    let rest = part.strip_prefix("cd")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim();
    (!rest.is_empty() && !rest.starts_with('-')).then_some(rest)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_capture;
