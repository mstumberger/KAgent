//! What the page reads and changes (mcp-client.md sections 1, 5 and 7): the servers with their state and tools, Add, the switches,
//! Remove. Every change is the owner's, through the routes; the agent has no tool that reaches this.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{json, Value};

use super::config::{self, Auth, Kind, ServerConfig, ServerSecrets, ToolPref};
use super::remote;
use super::{Mcp, State};

/// The description the owner accepted is kept this long.
const ACCEPTED_CHARS: usize = 1024;

impl Mcp {
    /// `GET /api/mcp`.
    pub fn view(&self) -> Value {
        let cfg = self.cfg.lock().unwrap().clone();
        let servers: Vec<Value> = cfg.servers.iter().map(|s| self.server_view(s)).collect();
        json!({"enabled": self.master(), "error": self.load_error.lock().unwrap().clone(), "servers": servers})
    }

    fn server_view(&self, s: &ServerConfig) -> Value {
        let state = self.state_of(&s.name);
        let error = match &state {
            State::Failed(reason) | State::SignIn(reason) => Some(self.redact(reason)),
            _ => None,
        };
        let listed = self.listed(&s.name);
        let tools: Vec<Value> = listed
            .iter()
            .map(|t| {
                let pref = s.tools.get(&t.remote.name).cloned().unwrap_or_default();
                let changed = !pref.accepted.is_empty() && pref.accepted != t.hash;
                json!({
                    "name": t.remote.name, "fullName": t.full, "description": self.redact(&t.remote.description),
                    "enabled": pref.enabled && !changed && t.refused.is_none(), "readOnly": pref.read_only,
                    "readOnlyHint": t.remote.read_only_hint, "destructiveHint": t.remote.destructive_hint,
                    "changed": changed, "acceptedDescription": pref.accepted_description, "refused": t.refused,
                })
            })
            .collect();
        // The change stream: only a server at an address that runs has one to report.
        let stream = (s.kind == Kind::Http && state == State::Running).then(|| self.server(&s.name).and_then(|sv| sv.rt.lock().unwrap().client.clone()).map(|c| c.stream())).flatten();
        let note = match &stream {
            Some(super::session::Stream::Ended(n)) => Some(self.redact(n)),
            _ => None,
        };
        json!({
            "changeStream": stream.as_ref().map(super::session::Stream::word), "changeStreamNote": note,
            "auth": if s.auth == Auth::Oauth { "oauth" } else { "headers" }, "oauth": self.oauth_view(s, &state),
            "name": s.name, "type": s.kind.word(), "url": s.url, "headers": s.headers, "local": s.local, "command": s.command, "args": super::args::shown_args(&s.args).items, "env": s.env, "cwd": s.cwd, "enabled": s.enabled,
            "state": state.word(), "error": error, "tools": tools, "log": self.log_tail(&s.name, 40),
        })
    }

    /// The sign-in of a server at an address, for its card (section 9.2): a server you sign in to, or one that asks for it. Never a
    /// token, never the address of the browser.
    fn oauth_view(&self, s: &ServerConfig, state: &State) -> Value {
        if s.kind != Kind::Http || (s.auth != Auth::Oauth && !matches!(state, State::SignIn(_))) {
            return Value::Null;
        }
        let sum = self.oauth.summary(&s.name);
        let waiting = self.oauth_waiting(&s.name);
        let word = if waiting.is_some() {
            "waiting"
        } else if sum.signed_in {
            "signed-in"
        } else {
            "sign-in"
        };
        json!({"state": word, "until": sum.expires_at, "renews": sum.renews, "again": sum.again, "authOrigin": sum.auth_origin, "scopes": sum.scopes, "endsAt": waiting})
    }

    /// `POST /api/mcp/servers`: the server is added (enabled) and started; its tools are all off.
    pub async fn add(self: &Arc<Self>, cfg: ServerConfig, values: ServerSecrets) -> Result<(), String> {
        cfg.check()?;
        if let Some(e) = self.load_error.lock().unwrap().clone() {
            return Err(format!("mcp.json does not parse, fix it first: {e}"));
        }
        if !cfg.cwd.trim().is_empty() && !std::path::Path::new(&cfg.cwd).is_dir() {
            return Err(format!("the folder {} does not exist", cfg.cwd));
        }
        for name in values.env.keys() {
            if !cfg.env.contains(name) {
                return Err(format!("a value for {name}, which is not in the environment names"));
            }
        }
        for (name, value) in &values.headers {
            if !cfg.headers.contains(name) {
                return Err(format!("a value for the header {name}, which is not in the header names"));
            }
            remote::valid_header_value(name, value)?;
        }
        if let Some(missing) = cfg.headers.iter().find(|h| !values.headers.contains_key(*h)) {
            return Err(format!("the header {missing} has no value"));
        }
        {
            let mut all = self.cfg.lock().unwrap();
            if all.server(&cfg.name).is_some() {
                return Err(format!("a server named '{}' exists", cfg.name));
            }
            all.servers.push(ServerConfig { tools: BTreeMap::new(), ..cfg.clone() });
        }
        let mut secrets = config::load_secrets(&self.deps.secret_path);
        if values.is_empty() {
            secrets.remove(&cfg.name);
        } else {
            secrets.insert(cfg.name.clone(), values);
        }
        config::save_secrets(&self.deps.secret_path, &secrets).map_err(|e| format!("the values were not saved: {e}"))?;
        self.refresh_secrets();
        self.save();
        self.make_server(&cfg.name);
        if cfg.enabled {
            let mcp = self.clone();
            let name = cfg.name.clone();
            tokio::spawn(async move {
                let _ = mcp.ensure_running(&name).await;
            });
        }
        Ok(())
    }

    /// `PUT /api/mcp/servers/<name>` with `enabled`.
    pub async fn set_enabled(self: &Arc<Self>, name: &str, enabled: bool) -> Result<(), String> {
        {
            let mut all = self.cfg.lock().unwrap();
            all.server_mut(name).ok_or_else(|| format!("no MCP server '{name}'"))?.enabled = enabled;
        }
        self.save();
        if enabled {
            let mcp = self.clone();
            let name = name.to_string();
            tokio::spawn(async move {
                let _ = mcp.restart(&name).await;
            });
        } else {
            self.oauth_cancel(name);
            self.stop(name, State::Off).await;
        }
        Ok(())
    }

    /// `DELETE /api/mcp/servers/<name>`: the process ends, the entry, the values and the log go.
    pub async fn remove(&self, name: &str) -> Result<(), String> {
        {
            let mut all = self.cfg.lock().unwrap();
            let before = all.servers.len();
            all.servers.retain(|s| s.name != name);
            if all.servers.len() == before {
                return Err(format!("no MCP server '{name}'"));
            }
        }
        self.oauth_cancel(name);
        self.stop(name, State::Off).await;
        self.servers.lock().unwrap().remove(name);
        // The sign-in goes with the server: its tokens, its client and the owner's yes (section 9.8).
        if let Err(e) = self.oauth.forget(name).await {
            tracing::warn!("the sign-in of {name} was not forgotten: {e}");
        }
        self.save();
        let mut secrets = config::load_secrets(&self.deps.secret_path);
        if secrets.remove(name).is_some() {
            let _ = config::save_secrets(&self.deps.secret_path, &secrets);
        }
        self.refresh_secrets();
        let _ = std::fs::remove_file(self.deps.log_dir.join(format!("{name}.log")));
        Ok(())
    }

    /// `PUT /api/mcp/servers/<name>/tools/<tool>`: the owner's two switches. Switching a tool on accepts what it says now.
    pub fn set_tool(&self, server: &str, tool: &str, enabled: Option<bool>, read_only: Option<bool>) -> Result<(), String> {
        let entry = self.listed(server).into_iter().find(|t| t.remote.name == tool).ok_or_else(|| format!("'{server}' lists no tool '{tool}' now"))?;
        if enabled == Some(true) {
            if let Some(why) = &entry.refused {
                return Err(format!("this tool cannot be offered: {why}"));
            }
        }
        {
            let mut all = self.cfg.lock().unwrap();
            let s = all.server_mut(server).ok_or_else(|| format!("no MCP server '{server}'"))?;
            let pref: &mut ToolPref = s.tools.entry(tool.to_string()).or_default();
            if let Some(e) = enabled {
                pref.enabled = e;
                if e {
                    pref.accepted = entry.hash.clone();
                    pref.accepted_description = entry.remote.description.chars().take(ACCEPTED_CHARS).collect();
                }
            }
            if let Some(r) = read_only {
                pref.read_only = r;
            }
        }
        self.save();
        Ok(())
    }
}
