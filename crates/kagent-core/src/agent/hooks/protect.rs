//! The protection of KAgent's own configuration (hooks.md section 5) and of its
//! credentials (token-guard.md). Hooks live in `settings.json` and run with the owner's
//! privileges, so the agent must not write them, nor the files that hold its other rules,
//! without a card. The agent never reads the API token nor a secret file: with the token
//! it could call the daemon's own API. Both go through the engine's `destructive` gate:
//! it asks in every mode (`full` control lets `always_ask` through, the finding of S27)
//! and is never remembered. A command that reads a credential or calls KAgent's own API is refused (`boundary`, `own_api`).

use std::path::{Component, Path, PathBuf};

mod backup;
pub mod boundary;
mod change;
pub mod gateway;
pub mod instructions;
pub mod keyring;
pub mod kube;
pub mod own_api;

pub(crate) use change::own_or_above;
pub use backup::{backup_made, backups_folder};
pub use change::{change_reason, journal_command, protected_change, protected_command};
pub use own_api::own_port;

/// Why a command line is refused in every permission mode, with no card (token-guard.md section 2): it reads a credential or calls
/// KAgent's own API, on its own port or through the Gateway, or unpacks a backup. `None`: it does neither, as far as reading it tells.
pub fn refusal(command: &str, cwd: Option<&str>) -> Option<String> {
    boundary::credential_refusal(command, cwd).or_else(|| own_api::refusal(command)).or_else(|| backup::refusal(command)).or_else(|| keyring::refusal(command))
}

tokio::task_local! {
    /// The project folder of the conversation a call belongs to, set around the call (`Agent::execute_call_from`).
    pub static WORK_FOLDER: Option<String>;
}

/// Where a command without a `cwd` runs (tools.md section 5): the conversation's project folder, else the owner's home. Never the
/// folder the daemon was started in: that is the installed release, one of the protected folders.
pub fn default_folder() -> PathBuf {
    WORK_FOLDER
        .try_with(|p| p.clone())
        .ok()
        .flatten()
        .filter(|p| !p.trim().is_empty())
        .or_else(crate::model::current_project)
        .map(PathBuf::from)
        .unwrap_or_else(home)
}

/// The folder a command with this `cwd` runs in; a relative one starts in the default folder.
pub fn command_folder(cwd: Option<&str>) -> PathBuf {
    match cwd.filter(|c| !c.trim().is_empty()) {
        Some(c) => resolve(c, &default_folder()),
        None => default_folder(),
    }
}

/// One credential file, or a folder of them, and what it is in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credential {
    pub path: PathBuf,
    pub what: &'static str,
    /// Every file in the folder `path` is one, whatever its name, and the folder itself counts (`<config>/gateway`).
    pub folder: bool,
}

impl Credential {
    fn file(path: PathBuf, what: &'static str) -> Self {
        Self { path, what, folder: false }
    }

    fn capture(path: &Path) -> Self {
        Self::file(path.to_path_buf(), "a page captured from the browser that waits for the owner's review")
    }

    /// `path` is this file, or this folder or anything in it.
    fn holds(&self, path: &Path) -> bool {
        path == self.path || (self.folder && path.starts_with(&self.path))
    }

    /// The sentence for the model and the owner (token-guard.md section 2).
    fn refusal(&self) -> String {
        let why = if self.what == "KAgent's own access token" { "; with it a command could approve its own requests" } else { "; the agent never sees it, in any permission mode" };
        format!("refused: this reads {} ({}){why}. {}.", self.what, tilde(&self.path), boundary::INSTEAD)
    }
}

/// A path as the owner writes it: under the home folder with `~`.
pub fn tilde(p: &Path) -> String {
    match p.strip_prefix(home()) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => p.display().to_string(),
    }
}

/// The files a call may not change without a card, the folder of the profiles, and the
/// files that hold a credential.
struct Protected {
    files: Vec<PathBuf>,
    /// `<config>/memory`: the memory files; a model that could write there could lift the hold of an imported file (change `reviewed` or `source`) or plant a memory of the owner's (memory.md section 11.1); the memory tools write through the daemon, not through the file tools, and READS of the folder stay as they are. `<config>/agents`, `<config>/workflows` and `<config>/coders`: every file in them is a profile or a recipe the agent runs with (workflows.md section 12.1). `<data>/runs`: the daemon's record of every workflow run (`run.json` with its pins, the plan, the long messages); a run's worktree is in the project, never here (workflows.md section 28.5). `<data>/evalsets` and `<data>/backtests`: what a backtest replays and what it did (section 32.1). `<data>/sessions`: the conversations, whose record holds the project its rule follows (routes.md section 12.12.4). `<data>/desk` and `<data>/tickets`: the queue, the counts and the limit that say what starts unattended, the plans a Go is for, and the mark of a text from outside (factory.md section 12.4). `<data>/deep-research`: the reports whose quotes KAgent vouches for (research.md section 7). `<config>/gateway`: the Gateway's keys and certificates (remote.md section 3.3).
    folders: Vec<PathBuf>,
    /// The API token, the secret files of the features that have a file fallback, and the Gateway's folder.
    credentials: Vec<Credential>,
    /// `<data>`: the sealed files of the audit log (`audit.<time>.jsonl`, footprint.md section 7.5) are the audit log too.
    data: Vec<PathBuf>,
    /// `<config>/memory`: a browser capture that waits for the owner's review there is refused to reads like a credential (memory.md
    /// section 11.1: it is held from every model, and unlike an imported file it has no original elsewhere).
    memory: PathBuf,
}

pub(crate) fn home() -> PathBuf {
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
    let mut all = Protected {
        files: [config.join("settings.json"), config.join("telegram.json"), config.join("telegram-strangers.json"), config.join("triggers.json"), config.join("mail-watch.json"), data.join("audit.jsonl"), data.join("tasks.json"), data.join("scorecard.jsonl"), data.join("net.sqlite"), data.join("net.sqlite-wal"), data.join("net.sqlite-shm"), config.join("mcp.json"), config.join("check-approvals.json"), config.join("skill-projects.json"), config.join("allow-list.json"), config.join("allow-list-rules-backup.json"), config.join("providers.json"), config.join("projects.json"), data.join("usage.sqlite"), data.join("usage.sqlite-wal"), data.join("usage.sqlite-shm"), config.join("gateway-key.json"), config.join("remote-devices.json"), config.join("remote-push.secret")].map(|p| lexical(&p)).to_vec(),
        folders: [config.join("agents"), config.join("memory"), config.join("workflows"), config.join("flows"), config.join("coders"), data.join("runs"), data.join("evalsets"), data.join("backtests"), data.join("sessions"), data.join("desk"), data.join("tickets"), data.join("triggers"), data.join("mail-watch"), data.join("deep-research"), data.join(SECCHECK_FOLDER), config.join(crate::remote::FOLDER), install_root()].map(|p| lexical(&p)).to_vec(),
        credentials: credentials(),
        data: vec![lexical(&data)],
        // Where the folder really is (the canonical form of a path is among its `forms`); written form while it does not exist.
        memory: memory_folder(),
    };
    // The owner's own certificate and key, when the Gateway is set to use them (remote.md section 5.2): they can be anywhere.
    let (certificate, key) = gateway::own_files();
    all.files.extend(certificate.into_iter().chain(key));
    // `<config>` or `<data>` may be a link (a folder of dotfiles): the same files are named by where they really are, too.
    for (written, real) in [&config, &data].into_iter().filter_map(|d| Some((lexical(d), std::fs::canonicalize(d).ok()?))).filter(|(w, r)| w != r) {
        for list in [&mut all.files, &mut all.folders, &mut all.data] {
            let moved: Vec<PathBuf> = list.iter().filter_map(|p| p.strip_prefix(&written).ok().map(|rest| real.join(rest))).collect();
            list.extend(moved);
        }
    }
    all
}

/// Every credential file, the ONE list of all tools (token-guard.md section 1), each also where the links of its folder lead.
pub fn credentials() -> Vec<Credential> {
    let (config, data) = dirs();
    let key = "a key or sign-in that KAgent keeps for another service";
    let mut out: Vec<Credential> = [("token", "KAgent's own access token"), ("router.secret", "the router's password"), ("telegram.secret", "the Telegram bot's token"), ("jira.secret", "the Jira token"), ("home-assistant.secret", "the Home Assistant token"), ("runs.secret", "the key that signs KAgent's runs"), ("agent-tokens.json", "the list of agent tokens"), ("projects.json", "the owner's list of projects and their rules")]
        .into_iter()
        .chain(["search.secret", "calendar.json", "maps.secret", "mcp.secret", "mcp-oauth.secret", "market-data.secret", "hf.secret", "voice-local.secret", "voice-groq.secret", "voice-openai.secret", "voice-deepgram.secret", "voice-elevenlabs.secret"].map(|n| (n, key)))
        .map(|(name, what)| Credential::file(config.join(name), what))
        .collect();
    // Any other secret file of a later feature, whatever its name.
    for e in std::fs::read_dir(&config).into_iter().flatten().flatten() {
        if e.path().extension().is_some_and(|x| x == "secret") && !out.iter().any(|c| c.path == e.path()) {
            out.push(Credential::file(e.path(), key));
        }
    }
    out.extend(gateway::credentials(&config));
    // security-checks.md section 2: no tool reads the proofs and findings, so nothing can forge or leak them.
    out.push(Credential { path: data.join(SECCHECK_FOLDER), what: "the store of the security checks", folder: true });
    out.extend(kube::credentials(&home()));
    out.extend(backup::credentials(&data));
    if holds_provider_key(&config.join("providers.json")) {
        out.push(Credential::file(config.join("providers.json"), "the model providers' keys"));
    }
    out.extend(["tracker.sqlite", "tracker.sqlite-wal", "tracker.sqlite-shm"].map(|n| Credential::file(data.join(n), "the owner's time tracker records")));
    // The agent token of the `kagent` program (agent-integration.md section 4).
    let agent = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(".config")).join("kagent-agent/token");
    out.push(Credential::file(agent, "the access token of the kagent program"));
    out.push(Credential::file(codex_auth(), "the sign-in of the Codex coding tool"));
    let mut all: Vec<Credential> = Vec::new();
    for c in out {
        let c = Credential { path: lexical(&c.path), ..c };
        if let (Some(parent), Some(name)) = (c.path.parent().and_then(|p| std::fs::canonicalize(p).ok()), c.path.file_name()) {
            if parent.join(name) != c.path {
                all.push(Credential { path: parent.join(name), ..c });
            }
        }
        all.push(c);
    }
    all
}

/// Whether a provider key stands in the file in plain (no keyring, `secrets.rs`): the file is a credential then.
fn holds_provider_key(path: &Path) -> bool {
    fn key(v: &serde_json::Value) -> bool {
        match v {
            serde_json::Value::Object(m) => m.iter().any(|(k, v)| (k == "apiKey" && v.as_str().is_some_and(|s| !s.is_empty())) || key(v)),
            serde_json::Value::Array(a) => a.iter().any(key),
            _ => false,
        }
    }
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).is_some_and(|v| key(&v))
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
/// a shell command that names it is refused (memory.md section 11.1).
pub fn is_waiting_capture(path: &str) -> bool {
    let memory = protected().memory;
    forms(path, Path::new(".")).iter().any(|p| waiting_capture_in(&memory, p))
}

/// Where the memory files really are.
fn memory_folder() -> PathBuf {
    let memory = dirs().0.join("memory");
    std::fs::canonicalize(&memory).unwrap_or_else(|_| lexical(&memory))
}

fn is_waiting(path: &Path) -> bool {
    waiting_capture_in(&memory_folder(), path)
}

impl Protected {
    /// `path` is one of the files, or inside the folder of the profiles or of the workflows, or the Gateway's unit.
    fn holds(&self, path: &Path) -> bool {
        self.files.iter().any(|f| path == f) || self.folders.iter().any(|d| path.starts_with(d)) || self.sealed_audit(path) || gateway::is_unit(path)
    }

    /// `<data>/audit.<digits, T, Z>.jsonl`.
    fn sealed_audit(&self, path: &Path) -> bool {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        path.parent().is_some_and(|d| self.data.iter().any(|own| d == own))
            && name.strip_prefix("audit.").and_then(|r| r.strip_suffix(".jsonl")).is_some_and(|mid| !mid.is_empty() && mid.chars().all(|c| c.is_ascii_digit() || c == 'T' || c == 'Z'))
    }

    /// `holds`, or `path` is a folder above one of them: removing it takes the file too.
    fn holds_or_above(&self, path: &Path) -> bool {
        self.holds(path) || self.files.iter().any(|f| f.starts_with(path))
    }

    /// A name with a wildcard (`settings*`, `kagent/*`) covers one of them or a folder above one, or something in one of the folders.
    fn wildcard_covers(&self, pattern: &Path) -> bool {
        self.folders.iter().any(|d| pattern.starts_with(d)) || self.files.iter().chain(self.folders.iter()).chain([&gateway::unit_file(&home())]).any(|n| n.ancestors().any(|a| boundary::covers(pattern, a)))
    }

    /// `path` is one of the credential files, in a folder of them, a backup anywhere, or a browser capture that waits for the owner's review.
    fn credential(&self, path: &Path) -> bool {
        self.credentials.iter().any(|c| c.holds(path)) || backup::is_backup(path) || waiting_capture_in(&self.memory, path)
    }
}

/// `~`, `~user` of this user, `$HOME` and `${HOME}` expanded; the quotes, the brackets and the backticks of the
/// line taken off.
fn expand(text: &str) -> String {
    let text = text.trim_matches(|c| matches!(c, '"' | '\'' | ')' | '}' | ';' | '`' | '(')).replace('"', "");
    if text == "~" {
        return home().to_string_lossy().to_string();
    }
    let home = home().to_string_lossy().to_string();
    let text = text.replace("${HOME}", &home).replace("$HOME", &home);
    // `~name` of this very user.
    let own = Path::new(&home).file_name().and_then(|n| n.to_str()).and_then(|n| text.strip_prefix('~')?.strip_prefix(n)).filter(|rest| rest.is_empty() || rest.starts_with('/'));
    if let Some(rest) = own {
        return format!("{home}{rest}");
    }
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
    // `link/../x`: the kernel takes `..` from where the link leads, and a file tool opens that file.
    if text.contains("..") {
        let raw = base.join(expand(text));
        if let (Some(parent), Some(name)) = (raw.parent(), raw.file_name()) {
            out.extend(std::fs::canonicalize(parent).ok().map(|p| p.join(name)));
        }
        out.extend(std::fs::canonicalize(&raw).ok());
    }
    if let (Some(parent), Some(name)) = (written.parent(), written.file_name()) {
        out.extend(std::fs::canonicalize(parent).ok().map(|p| p.join(name)));
    }
    out.extend(std::fs::canonicalize(&written).ok());
    out
}

/// Where a relative path of a shell command starts (`command_folder`).
/// Shared with the confinement check of full control (`permission/full.rs`).
pub(crate) fn base(cwd: Option<&str>) -> PathBuf {
    command_folder(cwd)
}

/// Whether a file the file tools may write is KAgent's own configuration: `settings.json`
/// (the hooks, the rules), a subagent profile, `telegram.json`, the audit log, the automations or
/// the projects of the skills (skills.md section 13).
pub fn is_protected(path: &str) -> bool {
    let protected = protected();
    forms(path, Path::new(".")).iter().any(|p| protected.holds(p))
}

/// Whether `path`, written in the folder `base`, is anything of KAgent's own: in its configuration or data folder, one of the protected files,
/// a credential or a skill. For a call nobody looks at before it is made (flows.md section 3.5), so wider than `is_protected`.
pub(crate) fn kagents_own(path: &str, base: &Path) -> bool {
    let (roots, protected) = (own_roots(), protected());
    forms(path, base).iter().any(|p| roots.iter().any(|r| p.starts_with(r)) || protected.holds(p) || protected.credential(p) || instructions::is_skill(&p.to_string_lossy()))
}

/// `<config>` and `<data>` as they are written and where they lead.
fn own_roots() -> Vec<PathBuf> {
    let (config, data) = dirs();
    [config, data].iter().flat_map(|d| [Some(lexical(d)), std::fs::canonicalize(d).ok()]).flatten().collect()
}

/// `kagents_own`, or a folder above any of it: what a tool that reads everything below a folder may not be given.
pub(crate) fn kagents_own_below(path: &str, base: &Path) -> bool {
    kagents_own(path, base) || own_or_above(path, base) || forms(path, base).iter().any(|p| own_roots().iter().any(|r| r.starts_with(p)))
}

/// A path of a file tool in full, for a card.
pub fn resolved(path: &str) -> PathBuf {
    resolve(path, Path::new("."))
}

/// Whether a path names one of KAgent's credential files: the API token, or the secret
/// file of a feature (token-guard.md). The file tools refuse them, in every mode.
pub fn is_credential(path: &str) -> bool {
    let protected = protected();
    forms(path, Path::new(".")).iter().any(|p| protected.credential(p))
}

/// `<data>/seccheck` (security-checks.md section 9).
pub const SECCHECK_FOLDER: &str = "seccheck";

/// Why a file tool may not touch `path`: it is the store of the security checks or in it. No card opens it, to read or to write.
pub fn seccheck_refusal(tool: &str, input: &serde_json::Value) -> Option<String> {
    if !matches!(tool, "read_file" | "list_dir" | "search_files" | "write_file" | "write" | "edit_file" | "read_text" | "open" | "open_in_editor") {
        return None;
    }
    let store = dirs().1.join(SECCHECK_FOLDER);
    let stores = [Some(lexical(&store)), std::fs::canonicalize(&store).ok()];
    let named = ["path", "file_path", "target", "file"].iter().filter_map(|k| input.get(*k).or_else(|| input.get("image").and_then(|i| i.get(*k))).and_then(serde_json::Value::as_str));
    let inside = named.flat_map(|p| forms(p, &default_folder())).any(|p| stores.iter().flatten().any(|s| p.starts_with(s)));
    inside.then(|| "refused: this is the store of the security checks. No file tool reads or writes it, in any permission mode; `security_check report` says what it holds.".to_string())
}

/// The folder a parsed `cd` or `pushd` goes to.
fn cd_target_word(c: &crate::safety::shape::Cmd) -> Option<String> {
    if !matches!(c.name.as_str(), "cd" | "pushd") {
        return None;
    }
    let to = c.args.iter().map(|w| w.text.as_str()).find(|t| !t.starts_with('-'));
    Some(to.unwrap_or("~").to_string())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_backup;
#[cfg(test)]
mod tests_capture;
#[cfg(test)]
mod tests_seccheck;
#[cfg(test)]
mod tests_gateway;
