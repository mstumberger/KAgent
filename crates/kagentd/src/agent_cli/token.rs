//! Where the agent token comes from (agent-integration.md section 7): `KAGENT_AGENT_TOKEN`, else the file named by
//! `KAGENT_AGENT_TOKEN_FILE`, else `~/.config/kagent-agent/token`. Never an argument. A file that others can read is refused.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const ENV_TOKEN: &str = "KAGENT_AGENT_TOKEN";
pub const ENV_FILE: &str = "KAGENT_AGENT_TOKEN_FILE";

#[derive(Debug, PartialEq, Eq)]
pub enum TokenProblem {
    /// No token anywhere: how to make one.
    Missing(PathBuf),
    /// The file is readable by group or others.
    Open(PathBuf, u32),
    Unreadable(PathBuf, String),
    /// A value that is not an agent token (an owner's token, for one).
    NotAnAgentToken,
}

impl std::fmt::Display for TokenProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(p) => write!(
                f,
                "no agent token. Ask the owner to make one in KAgent (Settings -> Agents), then save it with: install -m 600 /dev/stdin {} (or set {ENV_TOKEN} / {ENV_FILE})",
                p.display()
            ),
            Self::Open(p, mode) => write!(f, "{} can be read by others (mode {:o}): run chmod 600 {}", p.display(), mode & 0o777, p.display()),
            Self::Unreadable(p, e) => write!(f, "cannot read {}: {e}", p.display()),
            Self::NotAnAgentToken => write!(f, "that is not an agent token (it starts with at_). KAgent's own token is never used here"),
        }
    }
}

/// `~/.config/kagent-agent/token`, or under `XDG_CONFIG_HOME`.
pub fn default_file() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))).unwrap_or_else(|| PathBuf::from("."));
    base.join("kagent-agent").join("token")
}

fn checked(value: &str) -> Result<String, TokenProblem> {
    let v = value.trim();
    if v.starts_with("at_") && v.len() > 10 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        Ok(v.to_string())
    } else {
        Err(TokenProblem::NotAnAgentToken)
    }
}

/// The token in `file`, if its mode lets nobody else read it.
pub fn from_file(file: &Path) -> Result<String, TokenProblem> {
    let meta = std::fs::metadata(file).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { TokenProblem::Missing(file.to_path_buf()) } else { TokenProblem::Unreadable(file.to_path_buf(), e.to_string()) })?;
    let mode = meta.permissions().mode();
    if mode & 0o077 != 0 {
        return Err(TokenProblem::Open(file.to_path_buf(), mode));
    }
    let text = std::fs::read_to_string(file).map_err(|e| TokenProblem::Unreadable(file.to_path_buf(), e.to_string()))?;
    checked(&text)
}

/// The token of this process: the environment first, then the file.
pub fn load() -> Result<String, TokenProblem> {
    if let Some(v) = std::env::var(ENV_TOKEN).ok().filter(|v| !v.trim().is_empty()) {
        return checked(&v);
    }
    let file = std::env::var_os(ENV_FILE).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(default_file);
    from_file(&file)
}
