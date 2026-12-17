//! Finding a coding tool and what it can do (coders.md section 5): the command, its version, and whether the options the adapter
//! uses are printed by its help. Only `--version` and the help are ever run here, never a job.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::adapter::Adapter;

/// What the page says of a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Installed,
    NotInstalled,
    NotSupported,
    /// Codex: its adapter is S36.
    ComesWithS36,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolState {
    pub tool: String,
    pub label: String,
    pub state: State,
    pub installed: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    pub install_link: Option<String>,
    /// Why it is not supported (the options its help does not print), or how to read the state.
    pub reason: Option<String>,
}

impl ToolState {
    /// Codex, as the list shows it until S36.
    pub fn codex() -> Self {
        Self { tool: "codex".into(), label: "Codex".into(), state: State::ComesWithS36, installed: false, path: None, version: None, install_link: None, reason: Some("its adapter comes with S36".into()) }
    }

    /// The reason a run of this tool cannot start now (`None`: it can).
    pub fn refusal(&self) -> Option<String> {
        match self.state {
            State::Installed => None,
            State::NotInstalled => Some(format!("{} is not installed: install it ({}) and log in as in a terminal; KAgent never installs it", self.label, self.install_link.as_deref().unwrap_or("see its site"))),
            State::NotSupported => Some(format!("{} {}: this version is not supported ({}); update it ({})", self.label, self.version.as_deref().unwrap_or(""), self.reason.as_deref().unwrap_or("its help lacks what KAgent uses"), self.install_link.as_deref().unwrap_or("see its site"))),
            State::ComesWithS36 => Some(format!("{} comes with a later stage", self.label)),
        }
    }
}

/// `binary` (an absolute path from the settings, else a command name) as a file on `PATH`.
pub fn find(binary: &str, command: &str) -> Option<PathBuf> {
    if !binary.is_empty() {
        return Some(PathBuf::from(binary)).filter(|p| p.is_file());
    }
    std::env::var_os("PATH").and_then(|path| std::env::split_paths(&path).map(|d| d.join(command)).find(|p| p.is_file()))
}

/// The output of `binary args` (stdout then stderr) within `limit`; `None` when it cannot be started or takes too long.
fn output(binary: &Path, args: &[&str], limit: Duration) -> Option<String> {
    let env = super::env::build(std::env::vars(), &[]);
    let mut child = None;
    // A program that was written a moment ago may still be "busy" (ETXTBSY) while another thread forks.
    for _ in 0..50 {
        match Command::new(binary).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).env_clear().envs(env.iter().map(|(k, v)| (k, v))).spawn() {
            Err(e) if e.raw_os_error() == Some(26) => std::thread::sleep(Duration::from_millis(20)),
            other => {
                child = other.ok();
                break;
            }
        }
    }
    let mut child = child?;
    let (mut out, mut err) = (child.stdout.take()?, child.stderr.take()?);
    let reader = std::thread::spawn(move || {
        let (mut a, mut b) = (String::new(), String::new());
        let _ = out.read_to_string(&mut a);
        let _ = err.read_to_string(&mut b);
        a + &b
    });
    let end = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return reader.join().ok(),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// The state of one tool: found, its version, and whether its help prints every option the adapter uses.
pub fn probe(adapter: &dyn Adapter, binary_setting: &str) -> ToolState {
    let tool = adapter.tool();
    let mut state = ToolState { tool: tool.id().into(), label: tool.label().into(), state: State::NotInstalled, installed: false, path: None, version: None, install_link: Some(adapter.install_link().into()), reason: None };
    let Some(path) = find(binary_setting, adapter.command()) else { return state };
    state.path = Some(path.display().to_string());
    state.version = output(&path, &["--version"], Duration::from_secs(10)).and_then(|o| o.lines().next().map(|l| l.trim().to_string())).filter(|v| !v.is_empty());
    if state.version.is_none() {
        state.reason = Some("`--version` printed nothing".into());
        state.state = State::NotSupported;
        return state;
    }
    let help = output(&path, adapter.probe_args(), Duration::from_secs(10)).unwrap_or_default();
    let missing: Vec<&str> = adapter.required_options().iter().copied().filter(|o| !help.contains(o)).collect();
    if missing.is_empty() {
        state.state = State::Installed;
        state.installed = true;
    } else {
        state.state = State::NotSupported;
        state.reason = Some(format!("its help does not print {}", missing.join(", ")));
    }
    state
}

#[cfg(test)]
pub mod fake {
    //! A fake tool: a shell script that prints what a test wants. Never a real tool.
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    pub fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }
}

#[cfg(test)]
mod tests {
    use super::super::adapter::fake::Fake;
    use super::*;

    #[test]
    fn a_tool_is_not_installed_installed_or_not_supported() {
        let dir = tempfile::tempdir().unwrap();
        let (claude, opencode) = (Fake::claude(), Fake { tool: kagent_core::agent::children::CoderTool::Opencode, options: &["--format", "--model"], result_line: false });
        let missing = probe(&claude, &dir.path().join("none").display().to_string());
        assert_eq!((missing.state, missing.installed, missing.path.clone()), (State::NotInstalled, false, None));
        assert!(missing.refusal().unwrap().contains("https://example.invalid/install"), "the install link is in the message");
        let ok = fake::script(dir.path(), "claude", "case \"$1\" in --version) echo '2.1.332 (Claude Code)';; *) echo '--fake-option';; esac");
        let found = probe(&claude, &ok.display().to_string());
        assert_eq!((found.state, found.version.as_deref()), (State::Installed, Some("2.1.332 (Claude Code)")));
        assert!(found.refusal().is_none());
        // An old version: the help lacks an option the adapter passes. Never run with a guess.
        let old = fake::script(dir.path(), "opencode", "case \"$1\" in --version) echo '0.1.0';; *) echo '--model';; esac");
        let unsupported = probe(&opencode, &old.display().to_string());
        assert_eq!(unsupported.state, State::NotSupported);
        assert!(unsupported.reason.as_deref().unwrap().contains("--format"), "{unsupported:?}");
        assert!(unsupported.refusal().unwrap().contains("not supported"));
    }

    #[test]
    fn codex_is_listed_as_coming_later() {
        let codex = ToolState::codex();
        assert_eq!(codex.state, State::ComesWithS36);
        assert!(codex.refusal().is_some());
    }
}
