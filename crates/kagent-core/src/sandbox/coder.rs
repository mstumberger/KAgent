//! The files-only box of a coding agent (workflows.md section 29.7, security work): the whole system read-only, the task's folder and
//! the agent's own folders writable, the deny list hidden, a private `/tmp`, its own process ids; the network stays on (the agent talks
//! to its provider) and the agent's own login is kept. Off by default per project; not verified with the real programs.

use std::path::{Path, PathBuf};

use super::grants::{Forbidden, MASKED_IN_HOME};
use crate::agent::children::external::CoderTool;

/// The folders and files of the agent itself that it writes: its login, settings, sessions and caches (relative to the home folder).
pub fn own_paths(tool: CoderTool) -> &'static [&'static str] {
    match tool {
        CoderTool::Claude => &[".claude", ".claude.json", ".claude.json.backup", ".config/claude", ".cache/claude", ".local/state/claude", ".local/share/claude"],
        CoderTool::Codex => &[".codex", ".cache/codex"],
        CoderTool::Opencode => &[".config/opencode", ".local/share/opencode", ".local/state/opencode", ".cache/opencode"],
        CoderTool::Agy => &[".gemini", ".config/agy", ".cache/agy", ".local/share/agy"],
    }
}

/// The files of the agent's own folders that hold commands it starts (hooks, MCP servers, plugins): read-only in the box when they
/// exist, so the model it runs cannot add a command that starts outside the box next time (relative to the home folder).
pub fn command_files(tool: CoderTool) -> &'static [&'static str] {
    match tool {
        CoderTool::Claude => &[".claude/settings.json", ".claude/settings.local.json", ".claude/hooks", ".claude/plugins", ".claude/commands", ".claude/agents", ".claude/skills"],
        CoderTool::Codex => &[".codex/config.toml"],
        CoderTool::Opencode => &[".config/opencode/opencode.json", ".config/opencode/opencode.jsonc", ".config/opencode/plugin", ".config/opencode/command", ".config/opencode/agent"],
        CoderTool::Agy => &[".gemini/settings.json", ".gemini/extensions", ".gemini/commands"],
    }
}

/// What stays a way out of the box, for the page: files that hold commands but that the program rewrites itself, and command files
/// that do not exist yet (the program can create them).
pub fn ways_out(tool: CoderTool) -> &'static str {
    match tool {
        CoderTool::Claude => "~/.claude.json (it holds MCP servers and Claude Code rewrites it), and a settings file it creates new",
        CoderTool::Codex => "a ~/.codex/config.toml it creates new",
        CoderTool::Opencode => "an OpenCode configuration file it creates new",
        CoderTool::Agy => "a ~/.gemini/settings.json it creates new",
    }
}

/// What the box hides: each entry of the deny list, the credential files of the home folder, and `extra` (KAgent's own config and data
/// folders), the ones that exist.
fn hidden(forbidden: &Forbidden, extra: &[PathBuf]) -> Vec<PathBuf> {
    let x11 = [".Xauthority", ".ICEauthority"].map(|n| forbidden.home().join(n));
    // The system's own folders of the deny list (`/dev`, `/proc`, `/run`, `/sys`, the X sockets in `/tmp`) are the box's own business: a
    // new `/dev`, `/proc` and `/tmp`, an empty `/run`, and `/sys` read-only.
    let system = |p: &Path| !p.starts_with(forbidden.home()) && ["/dev", "/proc", "/sys", "/run", "/tmp"].iter().any(|s| p.starts_with(s));
    let mut out: Vec<PathBuf> = forbidden.deny().iter().cloned().chain(MASKED_IN_HOME.iter().map(|m| forbidden.home().join(m))).chain(x11).chain(extra.iter().cloned()).filter(|p| p.symlink_metadata().is_ok() && !system(p)).collect();
    out.sort();
    out.dedup();
    out
}

/// The bubblewrap line of a coder run of `tool` in `root` (canonical) with `read_only` (real paths in it) not writable, wrapping `inner` (the agent's own command line).
pub fn files_line(bwrap: &Path, tool: CoderTool, root: &Path, forbidden: &Forbidden, extra_hidden: &[PathBuf], read_only: &[PathBuf], inner: Vec<String>) -> Vec<String> {
    let s = |p: &Path| p.to_string_lossy().to_string();
    let mut a: Vec<String> = vec![s(bwrap), "--ro-bind".into(), "/".into(), "/".into(), "--dev".into(), "/dev".into(), "--proc".into(), "/proc".into(), "--tmpfs".into(), "/tmp".into()];
    a.extend(["--unshare-user", "--disable-userns", "--unshare-ipc", "--unshare-pid", "--unshare-uts", "--unshare-cgroup-try", "--die-with-parent", "--new-session"].map(String::from));
    // An empty `/run` (no docker socket, no system or session bus, no keyring), with only what name resolution needs, read-only.
    a.extend(["--tmpfs".into(), "/run".into()]);
    for keep in ["/run/systemd/resolve", "/run/resolvconf", "/run/NetworkManager/resolv.conf", "/run/nscd"] {
        if Path::new(keep).exists() {
            a.extend(["--ro-bind".into(), keep.into(), keep.into()]);
        }
    }
    a.extend(["--remount-ro".into(), "/run".into()]);
    for p in hidden(forbidden, extra_hidden) {
        if p.is_dir() {
            a.extend(["--tmpfs".into(), s(&p)]);
        } else {
            a.extend(["--ro-bind".into(), "/dev/null".into(), s(&p)]);
        }
    }
    // The agent's own folders, writable even where the deny list covers them; then the task's folder.
    for rel in own_paths(tool) {
        let p = forbidden.home().join(rel);
        if p.symlink_metadata().is_ok() && !p.is_symlink() {
            a.extend(["--bind".into(), s(&p), s(&p)]);
        }
    }
    for rel in command_files(tool) {
        let p = forbidden.home().join(rel);
        if p.symlink_metadata().is_ok() {
            a.extend(["--ro-bind".into(), s(&p), s(&p)]);
        }
    }
    a.extend(["--bind".into(), s(root), s(root)]);
    // The protected paths of the run (section 31.4).
    for p in read_only {
        a.extend(["--ro-bind".into(), s(p), s(p)]);
    }
    // KAgent's own folder in the task's folder (other runs' worktrees) stays as it is (section 29.4).
    let kagent = root.join(".kagent");
    if kagent.is_dir() && !kagent.is_symlink() {
        a.extend(["--ro-bind".into(), s(&kagent), s(&kagent)]);
    }
    // The worktree's `.git` (a file naming the common git folder) stays as it is: no git folder is writable (section 29.9).
    let dotgit = root.join(".git");
    if dotgit.symlink_metadata().is_ok() {
        a.extend(["--ro-bind".into(), s(&dotgit), s(&dotgit)]);
    }
    a.extend(["--chdir".into(), s(root), "--".into()]);
    a.extend(inner);
    a
}

impl super::worker::WorkerBox {
    /// How a coder run of `tool` in `root` is wrapped in the files-only box: the wrapper of its command line, or the refusal when the
    /// machine has no sandbox (the owner sees it once on the run's page, section 29.5). `extra_hidden`: KAgent's own folders.
    pub async fn coder_wrap(&self, tool: CoderTool, root: &Path, extra_hidden: Vec<PathBuf>) -> Result<impl FnOnce(Vec<String>) -> Vec<String> + Send + 'static, String> {
        let state = (self.state)().await;
        if !state.available {
            if let Some(tell) = &self.missing {
                tell(&state.reason);
            }
            return Err(super::worker::no_sandbox(&state.reason).replace("this project's workers run their commands in a sandbox", "this project's coding agents run in a files-only sandbox"));
        }
        let root = std::fs::canonicalize(root).map_err(|e| format!("{}: {e}", root.display()))?;
        let read_only = self.read_only(&root).await?;
        let forbidden = self.forbidden.clone();
        Ok(move |inner: Vec<String>| files_line(&state.program, tool, &root, &forbidden, &extra_hidden, &read_only, inner))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_hides_the_deny_list_and_binds_the_folder_and_the_agents_own() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        for d in [".ssh", ".claude", "wt/src", "kagent-config"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        std::fs::write(home.join(".netrc"), "machine x").unwrap();
        std::fs::write(home.join("wt/.git"), "gitdir: /x").unwrap();
        let forbidden = Forbidden::new(&home, &[]);
        let root = home.join("wt");
        let line = files_line(Path::new("/usr/bin/bwrap"), CoderTool::Claude, &root, &forbidden, &[home.join("kagent-config")], &[root.join("src")], vec!["claude".into(), "-p".into()]);
        let text = line.join(" ");
        let h = home.to_string_lossy();
        assert!(text.starts_with("/usr/bin/bwrap --ro-bind / / --dev /dev --proc /proc --tmpfs /tmp --unshare-user --disable-userns --unshare-ipc --unshare-pid --unshare-uts --unshare-cgroup-try --die-with-parent --new-session --tmpfs /run"), "{text}");
        assert!(text.contains("--remount-ro /run") && !text.contains("/run/user") && !text.contains("docker"), "{text}");
        assert!(!line.iter().any(|a| a == "--unshare-net" || a == "--unshare-all"), "the network stays on");
        assert!(text.contains(&format!("--tmpfs {h}/.ssh")) && text.contains(&format!("--ro-bind /dev/null {h}/.netrc")) && text.contains(&format!("--tmpfs {h}/kagent-config")), "{text}");
        assert!(text.contains(&format!("--bind {h}/.claude {h}/.claude")), "{text}");
        assert!(text.contains(&format!("--bind {h}/wt {h}/wt --ro-bind {h}/wt/src {h}/wt/src --ro-bind {h}/wt/.git {h}/wt/.git --chdir {h}/wt -- claude -p")), "{text}");
    }
}
