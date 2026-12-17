//! `<config>/mcp.json` and `<config>/mcp.secret` (mcp-client.md section 1): the servers, the owner's switches per tool, and the
//! values of the environment variables that a server gets. The secret file is apart so that no view, log or notice holds a value.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::remote;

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

/// How a server at an address is signed in to (mcp-client.md section 9.2): the owner's headers (or none), or OAuth.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Auth {
    #[default]
    Headers,
    Oauth,
}

impl Auth {
    fn is_headers(&self) -> bool {
        *self == Self::Headers
    }
}

/// What a server is: a local command over stdio, or an address (mcp-client.md section 8).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Stdio,
    Http,
}

impl Kind {
    fn is_stdio(&self) -> bool {
        *self == Self::Stdio
    }
    pub fn word(&self) -> &'static str {
        match self {
            Self::Stdio => "stdio",
            Self::Http => "http",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServerConfig {
    pub name: String,
    #[serde(default, rename = "type", skip_serializing_if = "Kind::is_stdio")]
    pub kind: Kind,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// The names of the variables the server gets; the values are in `mcp.secret`.
    #[serde(default)]
    pub env: Vec<String>,
    /// The working folder; empty: the owner's home.
    #[serde(default)]
    pub cwd: String,
    /// `http` only: the address of the server.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// `http` only: the NAMES of the headers; the values are in `mcp.secret`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<String>,
    /// `http` only: the owner says the server is on his machine or network.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local: bool,
    /// `http` only: `oauth` when the server is signed in to (section 9); the tokens are in the sign-in store, never here.
    #[serde(default, skip_serializing_if = "Auth::is_headers")]
    pub auth: Auth,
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
    // The built-in code graph's tools are `mcp__code-graph__*` (section 10.6): a server of the owner's cannot take the name.
    if name == crate::code_graph::SERVER_NAME {
        return Err(format!("the name {name} is KAgent's own (the code graph): choose another"));
    }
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
        if self.kind == Kind::Http {
            return self.check_http();
        }
        if !self.url.is_empty() || !self.headers.is_empty() || self.local || self.auth != Auth::Headers {
            return Err("a url, headers, local or auth belong to a server of type http (a program on this machine takes its secrets from its environment)".into());
        }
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

impl ServerConfig {
    fn check_http(&self) -> Result<(), String> {
        if !self.command.is_empty() || !self.args.is_empty() || !self.env.is_empty() || !self.cwd.is_empty() {
            return Err("a server at an address has no command, arguments, variables or folder".into());
        }
        remote::check_url(&self.url, self.local)?;
        if self.headers.len() > remote::MAX_HEADERS {
            return Err(format!("at most {} headers", remote::MAX_HEADERS));
        }
        let mut seen = std::collections::HashSet::new();
        for h in &self.headers {
            remote::valid_header_name(h)?;
            if !seen.insert(h.to_ascii_lowercase()) {
                return Err(format!("the header {h} is given twice"));
            }
            if self.auth == Auth::Oauth && h.eq_ignore_ascii_case("authorization") {
                return Err("a server you sign in to gets its Authorization header from the sign-in: take the header out".into());
            }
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

/// The values of one server, kept apart: the variables of a command, the headers of an address. A server without headers is
/// written as the flat map of variables of the first version of the file, which old files still are (nothing is migrated).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ServerSecrets {
    pub env: BTreeMap<String, String>,
    pub headers: BTreeMap<String, String>,
}

impl ServerSecrets {
    pub fn env(env: BTreeMap<String, String>) -> Self {
        Self { env, headers: BTreeMap::new() }
    }
    pub fn is_empty(&self) -> bool {
        self.env.is_empty() && self.headers.is_empty()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Split {
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Stored {
    Flat(BTreeMap<String, String>),
    Split(Split),
}

impl Serialize for ServerSecrets {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.headers.is_empty() {
            self.env.serialize(s)
        } else {
            Split { env: self.env.clone(), headers: self.headers.clone() }.serialize(s)
        }
    }
}

impl<'de> Deserialize<'de> for ServerSecrets {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match Stored::deserialize(d)? {
            Stored::Flat(env) => Self { env, headers: BTreeMap::new() },
            Stored::Split(s) => Self { env: s.env, headers: s.headers },
        })
    }
}

/// `server -> its values`.
pub type Secrets = BTreeMap<String, ServerSecrets>;

pub fn load_secrets(path: &Path) -> Secrets {
    std::fs::read(path).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default()
}

pub fn save_secrets(path: &Path, secrets: &Secrets) -> std::io::Result<()> {
    write_private(path, &serde_json::to_vec_pretty(secrets).unwrap_or_default())
}

/// Written beside, then moved over the file, readable by the owner only.
fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    kagent_core::atomic::write_with(path, data, kagent_core::atomic::Options::PRIVATE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(name: &str) -> ServerConfig {
        ServerConfig { name: name.into(), command: "x".into(), enabled: true, ..Default::default() }
    }

    #[test]
    fn names_are_checked() {
        for ok in ["a", "files", "my-server2"] {
            assert!(valid_name(ok).is_ok(), "{ok}");
        }
        for bad in ["", "Files", "1a", "a_b", "a b", "a__b", &"a".repeat(21), "code-graph"] {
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

    fn remote_server(name: &str, url: &str) -> ServerConfig {
        ServerConfig { name: name.into(), kind: Kind::Http, url: url.into(), headers: vec!["Authorization".into()], enabled: true, ..Default::default() }
    }

    #[test]
    fn an_address_entry_round_trips_and_an_old_file_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mcp.json");
        let cfg = McpConfig { servers: vec![remote_server("gozd", "https://gozd.example/mcp"), server("files")] };
        cfg.save(&path).unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains(r#""type": "http""#) && !raw.contains(r#""type": "stdio""#) && !raw.contains("local"), "{raw}");
        assert_eq!(McpConfig::load(&path).unwrap(), cfg);
        std::fs::write(&path, r#"{"servers":[{"name":"a","command":"x","args":[],"env":["T"],"cwd":"","enabled":true,"tools":{}}]}"#).unwrap();
        assert_eq!(McpConfig::load(&path).unwrap().servers[0].kind, Kind::Stdio, "a file of before the field");
        let signed = McpConfig { servers: vec![ServerConfig { headers: vec!["X-Team".into()], auth: Auth::Oauth, ..remote_server("s", "https://s.example/mcp") }] };
        signed.save(&path).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains(r#""auth": "oauth""#));
        assert_eq!(McpConfig::load(&path).unwrap(), signed, "an oauth entry round-trips; another header is fine");
        for bad in [
            r#"{"servers":[{"name":"a","type":"http","url":"https://x.example/m","command":"x"}]}"#,
            r#"{"servers":[{"name":"a","type":"http","url":"https://x.example/m","headers":["Host"]}]}"#,
            r#"{"servers":[{"name":"a","type":"http","url":"https://x.example/m","headers":["X-A","x-a"]}]}"#,
            r#"{"servers":[{"name":"a","type":"http","url":"http://x.example/m"}]}"#,
            r#"{"servers":[{"name":"a","type":"http","url":"https://127.0.0.1/m"}]}"#,
            r#"{"servers":[{"name":"a","command":"x","url":"https://x.example/m"}]}"#,
            r#"{"servers":[{"name":"a","type":"http","url":"https://x.example/m","headres":[]}]}"#,
            r#"{"servers":[{"name":"a","command":"x","auth":"oauth"}]}"#,
            r#"{"servers":[{"name":"a","type":"http","url":"https://x.example/m","auth":"oauth","headers":["authorization"]}]}"#,
            r#"{"servers":[{"name":"a","type":"http","url":"https://x.example/m","auth":"basic"}]}"#,
        ] {
            std::fs::write(&path, bad).unwrap();
            assert!(McpConfig::load(&path).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_secret_file_keeps_variables_and_headers_apart_and_old_files_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mcp.secret");
        std::fs::write(&path, r#"{"files":{"TOKEN_A":"1"}}"#).unwrap();
        let old = load_secrets(&path);
        assert_eq!(old["files"].env["TOKEN_A"], "1");
        assert!(old["files"].headers.is_empty());
        let mut all = old;
        all.insert("gozd".into(), ServerSecrets { env: BTreeMap::new(), headers: BTreeMap::from([("Authorization".to_string(), "Bearer abc".to_string())]) });
        save_secrets(&path, &all).unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains(r#""TOKEN_A": "1""#) && raw.contains(r#""headers""#), "{raw}");
        assert_eq!(load_secrets(&path), all);
        let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions());
        assert_eq!(mode & 0o777, 0o600);
    }
}
