//! The MCP step of the guide (import.md section 8): the servers at an address that other agents have in their configuration, offered
//! through the code of "Paste a config". Reads files and connects to nothing. A header value is read here and goes to `mcp.secret` at
//! a confirm; it is in no view, no error and no log line of this module (it writes none).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Value};

use crate::mcp_client::config::Kind;
use crate::mcp_client::paste::{corrected_name, from_entry, Pasted};
use crate::mcp_client::{remote, Mcp};

const MAX_ENTRIES: usize = 200;
const MAX_FOLDERS: usize = 50;
pub(super) const MAX_USER_FILE: u64 = 8 * 1024 * 1024;
const MAX_PROJECT_FILE: u64 = 1024 * 1024;
const AGENT: &str = "Claude Code";

/// One entry found, with the values still in it (they never leave this module's confirm).
#[derive(Debug, Clone)]
pub struct Found {
    pub key: String,
    pub agent: &'static str,
    pub place: String,
    pub pasted: Pasted,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileNote {
    pub agent: &'static str,
    pub path: String,
    pub entries: usize,
    pub error: Option<String>,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub files: Vec<FileNote>,
    /// Entries that start a program: counted, not offered.
    pub programs: usize,
    pub found: Vec<Found>,
}

/// The JSON of a regular file of at most `max` bytes. `Ok(None)`: it is not there. A link is not followed (a path named inside another
/// agent's file is untrusted).
pub(super) fn read_json(path: &Path, max: u64) -> Result<Option<Value>, String> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot be read ({})", e.kind())),
    };
    if !meta.is_file() {
        return Err("is not a regular file".into());
    }
    if meta.len() > max {
        return Err(format!("is over {} MiB: skipped", max / (1024 * 1024)));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("cannot be read ({})", e.kind()))?;
    serde_json::from_slice(&bytes).map(Some).map_err(|e| format!("does not parse ({e})"))
}

/// `programs`: an entry that starts a program is OFFERED, added off (ZCode's, section 8.1); else it is only counted.
pub(super) fn take(scan: &mut Scan, servers: Option<&Value>, key_prefix: &str, place: &str, path: &Path, agent: &'static str, programs: bool) {
    let Some(map) = servers.and_then(Value::as_object) else { return };
    let mut n = 0;
    for (name, entry) in map {
        if scan.found.len() >= MAX_ENTRIES {
            break;
        }
        let mut p = from_entry(name, entry);
        if p.kind == Kind::Stdio && p.problems.is_empty() {
            if !programs {
                scan.programs += 1;
                continue;
            }
            p.off = true;
        }
        n += 1;
        scan.found.push(Found { key: format!("{key_prefix}:{name}"), agent, place: place.to_string(), pasted: p });
    }
    scan.files.push(FileNote { agent, path: path.display().to_string(), entries: n, error: None });
}

/// Read the files of the other agents under `home`. No name is looked up and no socket is opened.
pub fn scan(home: &Path) -> Scan {
    let mut out = Scan::default();
    scan_claude(&mut out, home);
    super::mcp_zcode::scan(&mut out, home);
    out
}

fn scan_claude(out: &mut Scan, home: &Path) {
    let user = home.join(".claude.json");
    let doc = match read_json(&user, MAX_USER_FILE) {
        Ok(Some(d)) => d,
        Ok(None) => return,
        Err(e) => {
            out.files.push(FileNote { agent: AGENT, path: user.display().to_string(), entries: 0, error: Some(e) });
            return;
        }
    };
    take(out, doc.get("mcpServers"), "claude:user", "Claude Code, for all projects (.claude.json)", &user, AGENT, false);
    let mut folders: Vec<(&String, &Value)> = doc.get("projects").and_then(Value::as_object).map(|m| m.iter().collect()).unwrap_or_default();
    folders.sort_by(|a, b| a.0.cmp(b.0));
    for (folder, project) in folders.into_iter().take(MAX_FOLDERS) {
        take(out, project.get("mcpServers"), &format!("claude:project:{folder}"), &format!("Claude Code, project {folder} (.claude.json)"), &user, AGENT, false);
        let dir = PathBuf::from(folder);
        if !dir.is_absolute() || dir.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            continue;
        }
        let file = dir.join(".mcp.json");
        match read_json(&file, MAX_PROJECT_FILE) {
            Ok(Some(d)) => take(out, d.get("mcpServers"), &format!("claude:mcpjson:{folder}"), &format!("Claude Code, project {folder} (.mcp.json)"), &file, AGENT, false),
            Ok(None) => {}
            Err(e) => out.files.push(FileNote { agent: AGENT, path: file.display().to_string(), entries: 0, error: Some(e) }),
        }
    }
}

/// The variable names of the `${NAME}` placeholders of a value (never a default, which may be a value).
fn variables(value: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = value;
    while let Some(i) = rest.find("${") {
        let after = &rest[i + 2..];
        let name: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').take(64).collect();
        if !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
        rest = after;
    }
    out
}

/// An address as it is shown: no `user:password@`, no value of a query (a secret may be in either), no fragment.
pub fn shown_url(raw: &str) -> String {
    let Ok(url) = reqwest::Url::parse(raw.trim()) else { return "(not an address)".into() };
    let host = url.host_str().unwrap_or("?");
    let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
    let query = if url.query().is_some() { format!("?{}", url.query_pairs().map(|(k, _)| format!("{}=...", k.chars().take(40).collect::<String>())).collect::<Vec<_>>().join("&")) } else { String::new() };
    format!("{}://{host}{port}{}{query}", url.scheme(), url.path())
}

/// An argument as it is shown: the value of a `--name=value` whose name says secret (key, token, secret, password, auth) is dropped; a
/// `user:password@` part of an address is dropped too.
pub fn shown_arg(arg: &str) -> String {
    let t: String = arg.chars().take(200).collect();
    let secret_name = |k: &str| {
        let k = k.to_ascii_lowercase();
        ["key", "token", "secret", "passw", "auth", "credential"].iter().any(|w| k.contains(w))
    };
    match t.split_once('=') {
        Some((k, _)) if secret_name(k) => format!("{k}=..."),
        _ if t.contains("://") && t.contains('@') => t.split("://").next().map(|scheme| format!("{scheme}://...")).unwrap_or_default(),
        _ => t,
    }
}

fn free_name(base: &str, taken: &dyn Fn(&str) -> bool) -> String {
    for n in 2..100 {
        let tail = format!("-{n}");
        let mut head: String = base.chars().take(crate::mcp_client::config::MAX_NAME - tail.len()).collect();
        head = head.trim_end_matches('-').to_string();
        let candidate = format!("{head}{tail}");
        if !taken(&candidate) {
            return candidate;
        }
    }
    base.to_string()
}

/// What the owner chose for one entry.
#[derive(Debug, Default, Clone)]
pub struct Choice {
    pub name: Option<String>,
    pub local: Option<bool>,
    /// Values for the headers that have a placeholder.
    pub values: BTreeMap<String, String>,
}

/// The entry with the owner's choices applied and every check of the paste run on it.
pub fn prepare(found: &Found, mcp: &Mcp, choice: &Choice) -> Result<Pasted, String> {
    let mut p = found.pasted.clone();
    p.local = choice.local.unwrap_or(false);
    let program = p.kind == Kind::Stdio;
    for (header, value) in &choice.values {
        let slot = if program { p.env.get_mut(header) } else { p.headers.get_mut(header) };
        match slot {
            Some(v) if v.contains("${") => *v = value.clone(),
            Some(_) => return Err(format!("{header} has a value already: only a placeholder takes one here")),
            None => return Err(format!("this entry has no {} {header}", if program { "variable" } else { "header" })),
        }
    }
    let values = if program { &p.env } else { &p.headers };
    p.placeholders = values.iter().filter(|(_, v)| v.contains("${")).map(|(k, _)| k.clone()).collect();
    let taken = |n: &str| mcp.server_config(n).is_some();
    p.name = match &choice.name {
        Some(n) => n.trim().to_string(),
        None => {
            let base = if crate::mcp_client::config::valid_name(&p.original).is_ok() { p.original.clone() } else { corrected_name(&p.original) };
            if taken(&base) { free_name(&base, &taken) } else { base }
        }
    };
    p.suggested = None;
    mcp.check_pasted(&mut p);
    if p.problems.iter().any(|m| m.contains("exists")) {
        p.suggested = Some(free_name(&p.name, &taken));
    }
    Ok(p)
}

/// The view of a prepared entry. Names, never values.
pub fn view(found: &Found, p: &Pasted) -> Value {
    let host_local = reqwest::Url::parse(&p.url).ok().and_then(|u| crate::web::guard::host_of(&u)).is_some_and(|h| remote::is_local_host(&h));
    let program = p.kind == Kind::Stdio;
    let source = if program { &p.env } else { &p.headers };
    let placeholders: Vec<Value> = p.placeholders.iter().map(|h| json!({"header": h, "vars": variables(source.get(h).map(String::as_str).unwrap_or(""))})).collect();
    json!({
        "key": found.key, "agent": found.agent, "where": found.place, "original": p.original, "name": p.name, "renamed": p.name != p.original,
        "suggestedName": p.suggested, "url": if program { String::new() } else { shown_url(&p.url) }, "headers": p.headers.keys().collect::<Vec<_>>(), "placeholders": placeholders,
        "type": p.kind.word(), "command": p.command, "args": p.args.iter().map(|a| shown_arg(a)).collect::<Vec<_>>(), "env": p.env.keys().collect::<Vec<_>>(), "cwd": p.cwd, "off": p.off,
        "local": p.local, "needsLocal": host_local, "ignored": p.ignored, "problems": p.problems,
        "ok": p.problems.is_empty() && p.placeholders.is_empty(),
    })
}

/// `GET /api/import/mcp` as JSON.
pub fn scan_view(home: &Path, mcp: &Mcp) -> Value {
    let s = scan(home);
    let entries: Vec<Value> = s.found.iter().map(|f| prepare(f, mcp, &Choice::default()).map(|p| view(f, &p)).unwrap_or(Value::Null)).collect();
    json!({"files": s.files, "programs": s.programs, "entries": entries})
}
