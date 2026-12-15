//! The commands of `kagent mcp` (mcp-client.md section 8.5): each one is a call of the daemon's routes, the same as the page makes, so the
//! validation is the page's. Nothing here writes a file, and nothing prints a secret.

use std::time::Duration;

use serde_json::{json, Map, Value};

use super::client::{Client, Reply};
use super::exit;
use super::mcp_args::{AddSpec, Enable, McpCmd};

/// Reads an environment variable.
pub type Getenv = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// What the commands need of the process, so a test can give its own.
pub struct Ctx {
    pub getenv: Getenv,
    pub stdin: Box<dyn Fn() -> String + Send + Sync>,
    /// How long `add` waits for the server to connect (it starts in the daemon's background), and how often it asks.
    pub wait: Duration,
    pub poll: Duration,
    /// One line typed by the owner (the yes of `login`).
    pub line: Box<dyn Fn() -> String + Send + Sync>,
    /// Open an address in the owner's browser; false when it could not.
    pub open: Box<dyn Fn(&str) -> bool + Send + Sync>,
}

impl Ctx {
    pub fn process() -> Self {
        Self {
            getenv: Box::new(|k| std::env::var(k).ok()),
            stdin: Box::new(|| {
                let mut text = String::new();
                let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut text);
                text
            }),
            wait: Duration::from_secs(20),
            poll: Duration::from_millis(400),
            line: Box::new(|| {
                let mut text = String::new();
                let _ = std::io::stdin().read_line(&mut text);
                text
            }),
            open: Box::new(super::mcp_login::open_browser),
        }
    }
}

const HISTORY_NOTE: &str = "a token on the command line stays in your shell's history. Next time use --header-from-env \"Name=VAR\" or --header-stdin Name";

/// The body of the route `POST /api/mcp/servers` for an `add`, with the secrets read from where they were named.
pub fn add_body(spec: &AddSpec, ctx: &Ctx) -> Result<Value, String> {
    let mut body = Map::new();
    body.insert("name".into(), json!(spec.name));
    if spec.transport == "http" {
        let mut headers = Map::new();
        for (name, value) in &spec.headers {
            headers.insert(name.clone(), json!(value));
        }
        for (name, var) in &spec.headers_from_env {
            let value = (ctx.getenv)(var).filter(|v| !v.is_empty()).ok_or_else(|| format!("the variable {var} (for the header {name}) is not set or is empty"))?;
            headers.insert(name.clone(), json!(value));
        }
        if spec.header_stdin.len() > 1 {
            return Err("only one header can be read from stdin".into());
        }
        for name in &spec.header_stdin {
            let value = (ctx.stdin)().trim_end_matches(['\n', '\r']).to_string();
            if value.is_empty() {
                return Err(format!("nothing was given on stdin for the header {name}"));
            }
            headers.insert(name.clone(), json!(value));
        }
        body.extend([("type".into(), json!("http")), ("url".into(), json!(spec.target)), ("headers".into(), Value::Object(headers)), ("local".into(), json!(spec.local))]);
    } else {
        let env: Map<String, Value> = spec.env.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        body.extend([("type".into(), json!("stdio")), ("command".into(), json!(spec.target)), ("args".into(), json!(spec.args)), ("env".into(), Value::Object(env))]);
    }
    Ok(Value::Object(body))
}

pub(super) fn refusal(reply: &Reply) -> String {
    match reply.status {
        0 => reply.body["error"]["message"].as_str().unwrap_or("KAgent does not answer").to_string(),
        401 => "the daemon did not accept the owner's token (HTTP 401): is it the token of the running KAgent?".to_string(),
        403 => "the daemon refused this token for this route (HTTP 403): these commands take the owner's token".to_string(),
        s => {
            let said = reply.body["error"]["message"].as_str().unwrap_or("it failed");
            let more = if said.contains("on my network") { " (on the command line: add --local)" } else { "" };
            format!("{said}{more} (HTTP {s})")
        }
    }
}

pub(super) fn ok(reply: &Reply) -> bool {
    (200..300).contains(&reply.status)
}

fn find<'a>(view: &'a Value, name: &str) -> Option<&'a Value> {
    view["servers"].as_array()?.iter().find(|s| s["name"] == name)
}

fn target(s: &Value) -> String {
    if s["type"] == "http" {
        let headers: Vec<String> = s["headers"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|h| format!("{h}: <set>")).collect();
        format!("{}{}", s["url"].as_str().unwrap_or(""), if headers.is_empty() { String::new() } else { format!("  [{}]", headers.join(", ")) })
    } else {
        let args: Vec<&str> = s["args"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        std::iter::once(s["command"].as_str().unwrap_or("")).chain(args).collect::<Vec<_>>().join(" ")
    }
}

fn counts(s: &Value) -> (usize, usize) {
    let tools = s["tools"].as_array().cloned().unwrap_or_default();
    (tools.iter().filter(|t| t["enabled"] == true).count(), tools.len())
}

fn list_text(view: &Value) -> String {
    let servers = view["servers"].as_array().cloned().unwrap_or_default();
    if servers.is_empty() {
        return "no MCP servers".into();
    }
    servers.iter().map(|s| {
        let (on, all) = counts(s);
        format!("{:<20} {:<6} {:<9} {on}/{all} tools on  {}", s["name"].as_str().unwrap_or("?"), s["type"].as_str().unwrap_or("stdio"), s["state"].as_str().unwrap_or("?"), target(s))
    }).collect::<Vec<_>>().join("\n")
}

fn get_text(s: &Value) -> String {
    let (on, all) = counts(s);
    let mut out = format!("{}: {} ({}), {on}/{all} tools on\n{}", s["name"].as_str().unwrap_or("?"), s["state"].as_str().unwrap_or("?"), s["type"].as_str().unwrap_or("stdio"), target(s));
    if s["local"] == true {
        out.push_str("\non my network: yes");
    }
    if let Some(line) = super::mcp_login::state_line(s) {
        out.push_str(&format!("\nsign-in: {line}"));
    }
    if let Some(e) = s["error"].as_str() {
        out.push_str(&format!("\nerror: {e}"));
    }
    for t in s["tools"].as_array().into_iter().flatten() {
        let hint = match t["readOnlyHint"] { Value::Bool(true) => "hinted read-only", Value::Bool(false) => "hinted not read-only", _ => "no hint" };
        let marks = format!("{}{}", if t["enabled"] == true { "on " } else { "off" }, if t["readOnly"] == true { " read-only" } else { "" });
        out.push_str(&format!("\n  {:<28} {marks:<14} ({hint}) {}", t["name"].as_str().unwrap_or("?"), t["description"].as_str().unwrap_or("").lines().next().unwrap_or("").chars().take(70).collect::<String>()));
    }
    out
}

/// After an add: wait for the server to connect (it starts in the background) and say what it offers.
async fn after_add(c: &Client, name: &str, ctx: &Ctx, progress: &mut impl FnMut(String)) -> String {
    let mut waited = Duration::ZERO;
    loop {
        let view = c.get("/api/mcp").await;
        if let Some(s) = find(&view.body, name) {
            match s["state"].as_str() {
                Some("running") => {
                    let (_, all) = counts(s);
                    return format!("added {name}: {all} tools, all off.\nSwitch some on: kagent mcp tools {name} --enable read-only-hinted | all | <tool>...  (or Settings -> MCP servers)");
                }
                Some("failed") => {
                    progress(format!("{name} was added but did not connect: {}", s["error"].as_str().unwrap_or("it failed")));
                    return format!("added {name}; fix the problem above, then: kagent mcp test {name}");
                }
                _ => {}
            }
        }
        if waited >= ctx.wait {
            return format!("added {name}; it has not connected yet: kagent mcp get {name}");
        }
        tokio::time::sleep(ctx.poll).await;
        waited += ctx.poll;
    }
}

/// Run one command: the exit code and what goes to stdout. `progress` gets the lines for stderr.
pub async fn run(cmd: McpCmd, c: &Client, ctx: &Ctx, mut progress: impl FnMut(String)) -> (i32, String) {
    let view_of = || async { c.get("/api/mcp").await };
    match cmd {
        McpCmd::Help => (exit::OK, super::mcp_args::USAGE.to_string()),
        McpCmd::List => {
            let r = view_of().await;
            if ok(&r) { (exit::OK, list_text(&r.body)) } else { fail_with(&mut progress, &r) }
        }
        McpCmd::Get(name) => {
            let r = view_of().await;
            if !ok(&r) {
                return fail_with(&mut progress, &r);
            }
            match find(&r.body, &name) {
                Some(s) => (exit::OK, get_text(s)),
                None => {
                    progress(format!("no MCP server '{name}'"));
                    (exit::FAILED, String::new())
                }
            }
        }
        McpCmd::Add(spec) => {
            if spec.scope.is_some() {
                progress("--scope is ignored: KAgent has one list of servers (the owner's)".into());
            }
            let body = match add_body(&spec, ctx) {
                Ok(b) => b,
                Err(e) => {
                    progress(e);
                    return (exit::FAILED, String::new());
                }
            };
            if !spec.headers.is_empty() || !spec.env.is_empty() {
                progress(format!("note: {HISTORY_NOTE}"));
            }
            let r = c.post("/api/mcp/servers", &body).await;
            if !ok(&r) {
                return fail_with(&mut progress, &r);
            }
            (exit::OK, after_add(c, &spec.name, ctx, &mut progress).await)
        }
        McpCmd::AddJson { name, json: text } => {
            let mut entry: Value = match serde_json::from_str(&text) {
                Ok(v) => v,
                Err(e) => {
                    progress(format!("the JSON is not valid: {e}"));
                    return (exit::USAGE, String::new());
                }
            };
            let Some(obj) = entry.as_object_mut().filter(|o| !o.contains_key("mcpServers")) else {
                progress("give one entry: {\"type\":\"http\",\"url\":...,\"headers\":{...}} or {\"command\":...}".into());
                return (exit::USAGE, String::new());
            };
            obj.insert("name".into(), json!(name));
            let r = c.post("/api/mcp/paste", &json!({"text": entry.to_string(), "confirm": true})).await;
            if !ok(&r) {
                return fail_with(&mut progress, &r);
            }
            (exit::OK, after_add(c, &name, ctx, &mut progress).await)
        }
        McpCmd::Remove(name) => simple(&mut progress, c.delete(&format!("/api/mcp/servers/{name}")).await, format!("removed {name}")),
        McpCmd::Enable(name) => simple(&mut progress, c.put(&format!("/api/mcp/servers/{name}"), &json!({"enabled": true})).await, format!("{name} is on")),
        McpCmd::Disable(name) => simple(&mut progress, c.put(&format!("/api/mcp/servers/{name}"), &json!({"enabled": false})).await, format!("{name} is off")),
        McpCmd::Test(name) => {
            let r = c.post("/api/mcp/test", &json!({"name": name})).await;
            if !ok(&r) {
                return fail_with(&mut progress, &r);
            }
            if r.body["ok"] == true {
                let b = &r.body;
                (exit::OK, format!("ok: {} {} over {}, {} tools. Nothing was changed.", b["serverName"].as_str().unwrap_or(""), b["serverVersion"].as_str().unwrap_or(""), b["transport"].as_str().unwrap_or("?"), b["tools"]))
            } else {
                progress(r.body["error"].as_str().unwrap_or("the test failed").to_string());
                (exit::FAILED, String::new())
            }
        }
        McpCmd::Login(spec) => super::mcp_login::login(&spec, c, ctx, &mut progress).await,
        McpCmd::Logout(name) => simple(&mut progress, c.post(&format!("/api/mcp/servers/{name}/oauth/logout"), &json!({})).await, format!("signed out of {name}: its tokens are deleted")),
        McpCmd::Tools { name, enable, disable } => {
            if enable.is_none() && disable.is_empty() {
                let r = view_of().await;
                if !ok(&r) {
                    return fail_with(&mut progress, &r);
                }
                return match find(&r.body, &name) {
                    Some(s) => (exit::OK, get_text(s)),
                    None => {
                        progress(format!("no MCP server '{name}'"));
                        (exit::FAILED, String::new())
                    }
                };
            }
            let which = enable.map(|e| match e {
                Enable::All => json!("all"),
                Enable::ReadOnlyHinted => json!("read-only-hinted"),
                Enable::Named(n) => json!(n),
            });
            let mut body = json!({"disable": disable});
            if let Some(w) = which {
                body["enable"] = w;
            }
            let r = c.post(&format!("/api/mcp/servers/{name}/tools"), &body).await;
            if !ok(&r) {
                return fail_with(&mut progress, &r);
            }
            let changed = r.body["changed"].as_array().cloned().unwrap_or_default();
            let names = |action: &str| changed.iter().filter(|t| t["action"] == action).filter_map(|t| t["name"].as_str()).collect::<Vec<_>>().join(", ");
            let (on, off) = (names("enable"), names("disable"));
            let mut out = format!("switched on: {}\nswitched off: {}", if on.is_empty() { "nothing" } else { &on }, if off.is_empty() { "nothing" } else { &off });
            out.push_str("\nnone was marked read-only: that is your mark, per tool, on the page");
            (exit::OK, out)
        }
    }
}

fn simple(progress: &mut impl FnMut(String), r: Reply, done: String) -> (i32, String) {
    if ok(&r) { (exit::OK, done) } else { fail_with(progress, &r) }
}

pub(super) fn fail_with(progress: &mut impl FnMut(String), r: &Reply) -> (i32, String) {
    progress(refusal(r));
    (exit::FAILED, String::new())
}
