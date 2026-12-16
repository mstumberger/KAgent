//! The project's check commands (workflows.md section 16, security work): what a definition names, the rules a command must pass
//! (an argv list, never root, never destructive, no secret variable), the hash an approval is keyed by, the files a command names,
//! the store of the owner's approvals (`approvals.rs`) and sandbox policy (`policy.rs`), the runners (`run.rs`, `sandboxed.rs`) and the
//! facts they record (`facts.rs`).

pub mod approvals;
pub mod facts;
pub mod files;
pub mod gate;
pub mod policy;
pub mod run;
pub mod sandboxed;
pub(crate) mod step;

use std::path::{Component, Path};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use approvals::{Approval, ApprovalStore, NamedFile};
pub use facts::{CheckOutcome, CheckResult, SandboxFacts};
pub use policy::{Effective, ProjectPolicy, SandboxMode, Terms};
pub use run::{CheckRunner, DirectRunner, RunOutput, RunSpec, SandboxSpec};
pub use sandboxed::SandboxRunner;
pub use step::{confined, scrubbed_env, ALLOWED_ENV};

pub const MAX_CHECKS: usize = 8;
pub const MAX_ARGV: usize = 32;
pub const MAX_ARG_CHARS: usize = 1000;
pub const MAX_NAME_CHARS: usize = 60;
pub const MAX_ENV: usize = 8;
pub const DEFAULT_TIMEOUT: u32 = 600;
pub const MAX_TIMEOUT: u32 = 3600;
/// Files a command names that are hashed when it is approved.
pub const MAX_NAMED_FILES: usize = 8;

fn yes() -> bool {
    true
}

fn default_timeout() -> u32 {
    DEFAULT_TIMEOUT
}

fn is_true(b: &bool) -> bool {
    *b
}

/// One check command of a definition (workflows.md section 16.2). The owner writes it; nothing else does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct CheckCommand {
    pub name: String,
    pub argv: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default = "default_timeout")]
    pub timeout: u32,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<String>,
}

/// Words in a variable name that mark a secret: such a name is never passed to a check.
const SECRET_WORDS: [&str; 6] = ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD", "CREDENTIAL"];

/// A variable name a check may be given (`^[A-Z_][A-Z0-9_]{0,63}$`, not KAgent's, not a secret).
pub fn env_name_problem(name: &str) -> Option<String> {
    let mut chars = name.chars();
    let shape = name.len() <= 64 && chars.next().is_some_and(|c| c.is_ascii_uppercase() || c == '_') && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if !shape {
        return Some(format!("'{name}' is not a variable name (A-Z, 0-9 and _, at most 64)"));
    }
    if name.starts_with("KAGENT_") || SECRET_WORDS.iter().any(|w| name.contains(w)) {
        return Some(format!("'{name}': a check never gets a secret variable or one of KAgent's own"));
    }
    None
}

/// `cwd` is a plain relative subfolder: no absolute path, no `..`, no leading `-`.
pub fn cwd_problem(cwd: &str) -> Option<String> {
    if cwd.is_empty() || cwd.chars().count() > 200 || cwd.chars().any(char::is_control) {
        return Some("1 to 200 characters, no control character".into());
    }
    if cwd.starts_with('-') || Path::new(cwd).is_absolute() || Path::new(cwd).components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
        return Some(format!("'{cwd}' must be a subfolder of the task's folder (relative, no `..`)"));
    }
    None
}

/// The argv as one shell line with every word single quoted, for the `shell` tool's assessment.
pub fn as_line(argv: &[String]) -> String {
    argv.iter().map(|a| if !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%".contains(c)) { a.clone() } else { format!("'{}'", a.replace('\'', "'\\''")) }).collect::<Vec<_>>().join(" ")
}

/// Why `argv` is refused for a check: it runs as root or looks destructive by the `shell` tool's own assessment (tools.md section 5).
/// A nested `-c` line of a shell is part of the line and assessed with it. Refused, never asked.
pub fn command_problem(argv: &[String]) -> Option<String> {
    let line = as_line(argv);
    let roots = ["sudo", "doas", "pkexec", "su", "run0"];
    let named_root = argv.iter().any(|a| roots.contains(&a.rsplit('/').next().unwrap_or(a)));
    // The words of a nested shell line, the way the shell tool would see them.
    let nested = shell_line(argv);
    if named_root || crate::safety::runs_as_root(&line) || nested.as_deref().is_some_and(crate::safety::runs_as_root) {
        return Some("it runs a program as root: a check never does".into());
    }
    if crate::safety::looks_destructive(&line) || nested.as_deref().is_some_and(crate::safety::looks_destructive) {
        return Some("it looks destructive (it deletes, overwrites, kills or writes a file by a redirect): a check never is".into());
    }
    None
}

/// The line of `[sh, -c, "<line>"]` (any shell, any `-c` cluster), when argv is one.
fn shell_line(argv: &[String]) -> Option<String> {
    let shells = ["sh", "bash", "dash", "zsh", "ksh", "mksh", "fish", "busybox"];
    let program = argv.first()?.rsplit('/').next()?;
    if !shells.contains(&program) {
        return None;
    }
    let at = argv.iter().position(|a| a.starts_with('-') && !a.starts_with("--") && a.contains('c'))?;
    argv.get(at + 1).cloned()
}

impl CheckCommand {
    /// The rules of workflows.md section 16.2; `at` names the field (`checks[1]`).
    pub fn check(&self, at: &str) -> Result<(), String> {
        let n = self.name.chars().count();
        if self.name.trim().is_empty() || n > MAX_NAME_CHARS || self.name.chars().any(char::is_control) {
            return Err(format!("{at}.name: 1 to {MAX_NAME_CHARS} characters, no control character"));
        }
        if self.argv.is_empty() || self.argv.len() > MAX_ARGV {
            return Err(format!("{at}.argv: 1 to {MAX_ARGV} words, not {}", self.argv.len()));
        }
        for (i, a) in self.argv.iter().enumerate() {
            if a.is_empty() || a.chars().count() > MAX_ARG_CHARS || a.chars().any(char::is_control) {
                return Err(format!("{at}.argv[{i}]: 1 to {MAX_ARG_CHARS} characters, no control character"));
            }
        }
        if let Some(c) = &self.cwd {
            if let Some(why) = cwd_problem(c) {
                return Err(format!("{at}.cwd: {why}"));
            }
        }
        if !(1..=MAX_TIMEOUT).contains(&self.timeout) {
            return Err(format!("{at}.timeout: 1 to {MAX_TIMEOUT} seconds, not {}", self.timeout));
        }
        if self.env.len() > MAX_ENV {
            return Err(format!("{at}.env: at most {MAX_ENV} names"));
        }
        for name in &self.env {
            if let Some(why) = env_name_problem(name) {
                return Err(format!("{at}.env: {why}"));
            }
        }
        if let Some(why) = command_problem(&self.argv) {
            return Err(format!("{at}.argv: {why}"));
        }
        Ok(())
    }

    /// The hash an approval is keyed by (with the canonical project folder): the exact argv, the folder, the time limit and the sorted
    /// variable names. The name and `required` are not in it: they change nothing that runs.
    pub fn hash(&self) -> String {
        let mut env = self.env.clone();
        env.sort();
        env.dedup();
        let form = serde_json::json!({"v": 1, "argv": self.argv, "cwd": self.cwd.clone().unwrap_or_default(), "timeout": self.timeout, "env": env});
        hex(&Sha256::digest(form.to_string().as_bytes()))
    }

    /// The files of the project the command names directly (section 16.3), relative to the project, existing regular files inside it.
    pub fn named_files(&self, folder: &Path) -> Vec<String> {
        let Ok(root) = std::fs::canonicalize(folder) else { return Vec::new() };
        let base = match &self.cwd {
            Some(c) => root.join(c),
            None => root.clone(),
        };
        let scripts = [".sh", ".py", ".js", ".mjs", ".cjs", ".ts", ".rb", ".pl", ".bash"];
        let mut out: Vec<String> = Vec::new();
        for (i, a) in self.argv.iter().enumerate() {
            let named = if i == 0 { a.contains('/') } else { !a.starts_with('-') && (a.contains('/') || scripts.iter().any(|s| a.ends_with(s))) };
            if !named || out.len() >= MAX_NAMED_FILES {
                continue;
            }
            let Ok(path) = std::fs::canonicalize(base.join(a)) else { continue };
            if path.is_file() && path.starts_with(&root) {
                let rel = path.strip_prefix(&root).unwrap_or(&path).to_string_lossy().to_string();
                if !out.contains(&rel) {
                    out.push(rel);
                }
            }
        }
        out
    }
}

/// The checks of a definition: 0 to 8, each by the rules, names unique.
pub fn check_all(checks: &[CheckCommand]) -> Result<(), String> {
    if checks.len() > MAX_CHECKS {
        return Err(format!("checks: at most {MAX_CHECKS}, not {}", checks.len()));
    }
    for (i, c) in checks.iter().enumerate() {
        let at = format!("checks[{i}]");
        c.check(&at)?;
        if checks[..i].iter().any(|o| o.name.trim() == c.name.trim()) {
            return Err(format!("{at}.name: '{}' is used by an earlier check", c.name));
        }
    }
    Ok(())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 of a file, or `None` when it cannot be read; an empty text for a file over 4 MB ("too large to hash").
pub fn file_hash(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    if meta.len() > 4 * 1024 * 1024 {
        return Some(String::new());
    }
    std::fs::read(path).ok().map(|b| hex(&Sha256::digest(&b)))
}

#[cfg(test)]
mod tests;
