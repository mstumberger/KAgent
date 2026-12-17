//! The OWNER's token, for `kagent mcp` only (agent-integration.md section 7.1). Everything else of `kagent` uses an agent token and refuses
//! the owner's; these commands decide what runs on the machine and what the agent may call, so they take the owner's and refuse an agent's.
//! The token is the file `<config>/token` (mode 600), or the file named by `KAGENT_OWNER_TOKEN_FILE`; never an argument, never a variable.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const ENV_FILE: &str = "KAGENT_OWNER_TOKEN_FILE";

#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    Missing(PathBuf, bool),
    Open(PathBuf, u32),
    Unreadable(PathBuf, String),
    /// The file holds an agent token (`at_...`).
    AgentToken(PathBuf),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        const WHY: &str = "These commands decide what runs on this machine and what the agent may call, so they take the OWNER's token and never an agent's";
        match self {
            Self::Missing(p, true) => write!(f, "{WHY}. You have an agent token, which cannot add, change or test servers; the owner's token is the file {} and it is not there", p.display()),
            Self::Missing(p, false) => write!(f, "the owner's token is not at {}. Is KAgent set up for this user? ({ENV_FILE} names another file)", p.display()),
            Self::Open(p, mode) => write!(f, "{} can be read by others (mode {:o}): run chmod 600 {}", p.display(), mode & 0o777, p.display()),
            Self::Unreadable(p, e) => write!(f, "cannot read {}: {e}", p.display()),
            Self::AgentToken(p) => write!(f, "{WHY}; {} holds an agent token (it starts with at_)", p.display()),
        }
    }
}

/// `<config>/token` of KAgent: under `KAGENT_HOME/config`, else `~/.config/kagent` (or `XDG_CONFIG_HOME`).
pub fn default_file() -> PathBuf {
    if let Some(home) = std::env::var_os("KAGENT_HOME") {
        return PathBuf::from(home).join("config").join("token");
    }
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))).unwrap_or_else(|| PathBuf::from("."));
    base.join("kagent").join("token")
}

/// Whether the caller holds an agent token (it is the only thing an outside agent has): said in the refusal.
pub fn has_agent_token() -> bool {
    std::env::var("KAGENT_AGENT_TOKEN").is_ok_and(|v| !v.trim().is_empty()) || super::token::default_file().exists()
}

pub fn from_file(file: &Path, agent_token_here: bool) -> Result<String, Problem> {
    let meta = std::fs::metadata(file).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { Problem::Missing(file.to_path_buf(), agent_token_here) } else { Problem::Unreadable(file.to_path_buf(), e.to_string()) })?;
    let mode = meta.permissions().mode();
    if mode & 0o077 != 0 {
        return Err(Problem::Open(file.to_path_buf(), mode));
    }
    let text = std::fs::read_to_string(file).map_err(|e| Problem::Unreadable(file.to_path_buf(), e.to_string()))?;
    let token = text.trim();
    if token.starts_with("at_") {
        return Err(Problem::AgentToken(file.to_path_buf()));
    }
    if token.is_empty() {
        return Err(Problem::Missing(file.to_path_buf(), agent_token_here));
    }
    Ok(token.to_string())
}

pub fn load() -> Result<String, Problem> {
    let file = std::env::var_os(ENV_FILE).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(default_file);
    from_file(&file, has_agent_token())
}
