//! `<config>/mcp.json` and `<config>/mcp.secret` (mcp-client.md section 1): the servers, the owner's switches per tool, and the
//! values of the environment variables that a server gets. The secret file is apart so that no view, log or notice holds a value.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The longest server name (it is part of every tool name, which has 64 characters at most).
pub const MAX_NAME: usize = 20;

/// The owner's choice for one tool of a server.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolPref {
    /// A tool that was never switched on is off.
    #[serde(default)]
    pub enabled: bool,
    /// The owner says the tool changes nothing: no card in the chat. Never the server's own hint.
    #[serde(default)]
    pub read_only: bool,
    /// The hash of the name, description and schema the owner switched it on with (empty: never).
    #[serde(default)]
    pub accepted: String,
    /// The description the owner accepted (cut), to show beside a changed one.
    #[serde(default)]
    pub accepted_description: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServerConfig {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// The names of the variables the server gets; the values are in `mcp.secret`.
    #[serde(default)]
    pub env: Vec<String>,
    /// The working folder; empty: the owner's home.
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub tools: BTreeMap<String, ToolPref>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct McpConfig {
    #[serde(default)]
    pub servers: Vec<ServerConfig>,
}

/// `name`: `[a-z][a-z0-9-]{0,19}`.
pub fn valid_name(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let ok = chars.next().is_some_and(|c| c.is_ascii_lowercase()) && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') && name.len() <= MAX_NAME;
    if ok {
        Ok(())
    } else {
        Err(format!("the name is 1 to {MAX_NAME} characters: a letter, then letters, digits and hyphens (lower case)"))
    }
}

/// An environment variable name: `[A-Z_][A-Z0-9_]*`, and never one of KAgent's own.
pub fn valid_env_name(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let ok = chars.next().is_some_and(|c| c.is_ascii_uppercase() || c == '_') && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if !ok {
        return Err(format!("'{name}' is not a variable name (capital letters, digits and _)"));
    }
    if name.starts_with("KAGENT") {
        return Err(format!("'{name}' is one of KAgent's own variables: a server never gets those"));
    }
    Ok(())
}

impl ServerConfig {
    pub fn check(&self) -> Result<(), String> {
        valid_name(&self.name)?;
        if self.command.trim().is_empty() || self.command.contains(['\n', '\0']) {
            return Err("the command is empty or has a line break".into());
        }
        if self.args.iter().any(|a| a.contains('\0')) {
            return Err("an argument has a NUL character".into());
        }
        for name in &self.env {
            valid_env_name(name)?;
        }
        Ok(())
    }
}

impl McpConfig {
    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = match std::fs::read(path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let cfg: Self = serde_json::from_slice(&raw).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut seen = std::collections::HashSet::new();
        for s in &cfg.servers {
            s.check().map_err(|e| format!("{}: server '{}': {e}", path.display(), s.name))?;
            if !seen.insert(s.name.clone()) {
                return Err(format!("{}: the name '{}' is used twice", path.display(), s.name));
            }
        }
        Ok(cfg)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        write_private(path, &serde_json::to_vec_pretty(self).unwrap_or_default())
    }

    pub fn server(&self, name: &str) -> Option<&ServerConfig> {
        self.servers.iter().find(|s| s.name == name)
    }

    pub fn server_mut(&mut self, name: &str) -> Option<&mut ServerConfig> {
        self.servers.iter_mut().find(|s| s.name == name)
    }
}

/// `server -> variable -> value`.
pub type Secrets = BTreeMap<String, BTreeMap<String, String>>;

pub fn load_secrets(path: &Path) -> Secrets {
    std::fs::read(path).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default()
}

pub fn save_secrets(path: &Path, secrets: &Secrets) -> std::io::Result<()> {
    write_private(path, &serde_json::to_vec_pretty(secrets).unwrap_or_default())
}

/// Written beside, then moved over the file, readable by the owner only.
fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp: PathBuf = path.with_extension("tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    f.write_all(data)?;
    drop(f);
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(name: &str) -> ServerConfig {
        ServerConfig { name: name.into(), command: "x".into(), args: vec![], env: vec![], cwd: String::new(), enabled: true, tools: Default::default() }
    }

    #[test]
    fn names_are_checked() {
        for ok in ["a", "files", "my-server2"] {
            assert!(valid_name(ok).is_ok(), "{ok}");
        }
        for bad in ["", "Files", "1a", "a_b", "a b", "a__b", &"a".repeat(21)] {
            assert!(valid_name(bad).is_err(), "{bad}");
        }
        assert!(valid_env_name("GITHUB_TOKEN").is_ok() && valid_env_name("_X1").is_ok());
        for bad in ["", "lower", "A-B", "KAGENT_TOKEN", "KAGENT"] {
            assert!(valid_env_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_file_round_trips_private_and_a_typo_fails_loudly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mcp.json");
        assert_eq!(McpConfig::load(&path).unwrap(), McpConfig::default(), "no file: no servers");
        let mut cfg = McpConfig { servers: vec![server("files")] };
        cfg.servers[0].tools.insert("read".into(), ToolPref { enabled: true, read_only: true, accepted: "h".into(), accepted_description: "d".into() });
        cfg.save(&path).unwrap();
        assert_eq!(McpConfig::load(&path).unwrap(), cfg);
        let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions());
        assert_eq!(mode & 0o777, 0o600);
        std::fs::write(&path, r#"{"servers":[{"name":"a","command":"x","enabld":true}]}"#).unwrap();
        assert!(McpConfig::load(&path).unwrap_err().contains("enabld"));
        std::fs::write(&path, r#"{"servers":[{"name":"a","command":"x"},{"name":"a","command":"y"}]}"#).unwrap();
        assert!(McpConfig::load(&path).unwrap_err().contains("twice"));
        std::fs::write(&path, r#"{"servers":[{"name":"A_b","command":"x"}]}"#).unwrap();
        assert!(McpConfig::load(&path).is_err());
    }
}
