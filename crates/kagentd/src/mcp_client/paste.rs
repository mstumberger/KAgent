//! "Paste a config" (mcp-client.md section 8.4): the usual JSON of an MCP client becomes servers, after a preview. Nothing here adds
//! anything: `Mcp::paste` does, once the owner confirmed. Values (of headers and variables) stay in memory, are never part of the
//! preview, and go to the secret file when the servers are added.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use super::config::{valid_name, Kind, ServerConfig, ServerSecrets, MAX_NAME};
use super::remote;

#[derive(Debug, Clone, Default)]
pub struct Pasted {
    /// The name as pasted, and the name it would be added with.
    pub original: String,
    pub name: String,
    pub suggested: Option<String>,
    pub kind: Kind,
    pub url: String,
    pub command: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub headers: BTreeMap<String, String>,
    pub env: BTreeMap<String, String>,
    pub local: bool,
    /// Added switched off (a program found in another agent's file: the owner switches it on, `import.md` section 8.1).
    pub off: bool,
    pub placeholders: Vec<String>,
    pub ignored: Vec<String>,
    pub problems: Vec<String>,
}

/// A name that fits the rule, made from one that does not.
pub fn corrected_name(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.to_ascii_lowercase().chars() {
        let c = if c.is_ascii_lowercase() || c.is_ascii_digit() { c } else { '-' };
        if c == '-' && out.ends_with('-') {
            continue;
        }
        out.push(c);
    }
    let mut out = out.trim_matches('-').to_string();
    if !out.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
        out = format!("s{out}");
    }
    out.truncate(MAX_NAME);
    out.trim_end_matches('-').to_string()
}

fn text_of(v: &Value, what: &str, problems: &mut Vec<String>) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => {
            problems.push(format!("{what} is not a text"));
            None
        }
    }
}

fn map_of(entry: &Map<String, Value>, key: &str, problems: &mut Vec<String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    match entry.get(key) {
        None | Some(Value::Null) => {}
        Some(Value::Object(m)) => {
            for (k, v) in m {
                if let Some(t) = text_of(v, &format!("the value of {k}"), problems) {
                    out.insert(k.clone(), t);
                }
            }
        }
        Some(_) => problems.push(format!("{key} is not an object of names and values")),
    }
    out
}

/// One entry of a client's config (`{type, url, headers}` or `{command, args, env}`) as a proposed server. The importer reads the
/// files of other agents through this too: there is one set of rules.
pub fn from_entry(name: &str, e: &Value) -> Pasted {
    let mut p = Pasted { original: name.to_string(), name: name.to_string(), ..Default::default() };
    let Some(obj) = e.as_object() else {
        p.problems.push("the entry is not an object".into());
        return p;
    };
    let typed = obj.get("type").and_then(Value::as_str).map(str::to_ascii_lowercase);
    p.kind = match typed.as_deref() {
        Some("http" | "streamable-http" | "streamable_http" | "sse") => Kind::Http,
        Some("stdio") => Kind::Stdio,
        Some(other) => {
            p.problems.push(format!("the type '{}' is not one KAgent has (http, sse or stdio)", other.chars().take(20).collect::<String>()));
            Kind::Stdio
        }
        None if obj.contains_key("url") => Kind::Http,
        None => Kind::Stdio,
    };
    let known: &[&str] = if p.kind == Kind::Http { &["type", "url", "headers", "name"] } else { &["type", "command", "args", "env", "cwd", "name"] };
    p.ignored = obj.keys().filter(|k| !known.contains(&k.as_str())).cloned().collect();
    if p.kind == Kind::Http {
        match obj.get("url").and_then(Value::as_str) {
            Some(u) => p.url = u.trim().to_string(),
            None => p.problems.push("an http server needs a url".into()),
        }
        p.headers = map_of(obj, "headers", &mut p.problems);
        p.local = reqwest::Url::parse(&p.url).ok().and_then(|u| crate::web::guard::host_of(&u)).is_some_and(|h| remote::is_local_host(&h));
    } else {
        match obj.get("command").and_then(Value::as_str) {
            Some(c) => p.command = c.trim().to_string(),
            None => p.problems.push("a program needs a command".into()),
        }
        match obj.get("args") {
            None | Some(Value::Null) => {}
            Some(Value::Array(a)) => p.args = a.iter().filter_map(|v| text_of(v, "an argument", &mut p.problems)).collect(),
            Some(_) => p.problems.push("args is not a list".into()),
        }
        p.env = map_of(obj, "env", &mut p.problems);
        p.cwd = obj.get("cwd").and_then(Value::as_str).unwrap_or_default().to_string();
    }
    let values = if p.kind == Kind::Http { &p.headers } else { &p.env };
    p.placeholders = values.iter().filter(|(_, v)| v.contains("${")).map(|(k, _)| k.clone()).collect();
    p
}

/// The servers of a pasted text: `{"mcpServers": {name: entry}}`, `{name: entry}`, or one entry with a `name` beside it.
pub fn parse(text: &str) -> Result<Vec<Pasted>, String> {
    let value: Value = serde_json::from_str(text.trim()).map_err(|e| format!("that is not JSON ({e})"))?;
    let Some(top) = value.as_object() else { return Err("expected a JSON object".into()) };
    if let Some(servers) = top.get("mcpServers") {
        let Some(map) = servers.as_object() else { return Err("mcpServers is not an object of servers".into()) };
        return Ok(map.iter().map(|(n, e)| from_entry(n, e)).collect());
    }
    if top.contains_key("url") || top.contains_key("command") {
        let Some(name) = top.get("name").and_then(Value::as_str) else { return Err("this is one server: add a \"name\" field to say what to call it".into()) };
        return Ok(vec![from_entry(name, &value)]);
    }
    if top.is_empty() || !top.values().all(Value::is_object) {
        return Err("expected {\"mcpServers\": {...}}, a map of servers, or one server with a name".into());
    }
    Ok(top.iter().map(|(n, e)| from_entry(n, e)).collect())
}

impl Pasted {
    /// The entry and its values, checked as an add checks them.
    pub fn into_entry(self) -> Result<(ServerConfig, ServerSecrets), String> {
        let cfg = ServerConfig {
            name: self.name,
            kind: self.kind,
            command: self.command,
            args: self.args,
            env: self.env.keys().cloned().collect(),
            cwd: self.cwd,
            url: self.url,
            headers: self.headers.keys().cloned().collect(),
            local: self.local,
            // A pasted entry has no sign-in of its own: one without headers that is refused is signed in to on the page (section 9.2).
            auth: Default::default(),
            enabled: !self.off,
            tools: BTreeMap::new(),
        };
        Ok((cfg, ServerSecrets { env: self.env, headers: self.headers }))
    }

    /// What the page shows: names, never values.
    pub fn preview(&self) -> Value {
        json!({
            "original": self.original, "name": self.name, "suggestedName": self.suggested, "type": self.kind.word(),
            "url": self.url, "command": self.command, "args": self.args, "local": self.local,
            "headers": self.headers.keys().collect::<Vec<_>>(), "env": self.env.keys().collect::<Vec<_>>(),
            "placeholders": self.placeholders, "ignored": self.ignored, "problems": self.problems,
        })
    }

    /// The problems of this entry as the add would find them (not the placeholders: those are listed apart).
    pub fn check(&mut self, taken: &dyn Fn(&str) -> bool) {
        if valid_name(&self.name).is_err() {
            self.suggested = Some(corrected_name(&self.original));
            self.problems.push(valid_name(&self.name).unwrap_err());
        } else if taken(&self.name) {
            self.problems.push(format!("a server named '{}' exists", self.name));
        }
        for h in self.headers.keys() {
            if let Err(e) = remote::valid_header_name(h) {
                self.problems.push(e);
            }
        }
        for (h, v) in &self.headers {
            if !v.contains("${") {
                if let Err(e) = remote::valid_header_value(h, v) {
                    self.problems.push(e);
                }
            }
        }
        if self.problems.is_empty() {
            if let Err(e) = self.clone().into_entry().and_then(|(c, _)| c.check()) {
                self.problems.push(e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HTTP: &str = r#"{"type": "http", "url": "https://gozd.example/mcp", "headers": {"Authorization": "Bearer abc"}}"#;

    fn names(text: &str) -> Vec<(String, Kind)> {
        parse(text).unwrap().into_iter().map(|p| (p.original, p.kind)).collect()
    }

    #[test]
    fn the_three_usual_shapes_are_read() {
        assert_eq!(names(&format!(r#"{{"mcpServers": {{"gozd": {HTTP}, "files": {{"command": "npx", "args": ["-y", "x"], "env": {{"K": "v"}}}}}}}}"#)), [("files".into(), Kind::Stdio), ("gozd".into(), Kind::Http)]);
        assert_eq!(names(&format!(r#"{{"gozd": {HTTP}}}"#)), [("gozd".into(), Kind::Http)]);
        assert_eq!(names(r#"{"name": "gozd", "type": "sse", "url": "https://x.example/sse"}"#), [("gozd".into(), Kind::Http)]);
        assert_eq!(names(r#"{"name": "f", "command": "x"}"#), [("f".into(), Kind::Stdio)]);
        assert_eq!(names(r#"{"x": {"type": "streamable-http", "url": "https://x.example/m"}}"#)[0].1, Kind::Http);
        for bad in ["nope", "[]", "{}", r#"{"url": "https://x.example/m"}"#, r#"{"a": 1}"#, r#"{"mcpServers": []}"#] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn values_are_kept_apart_and_the_preview_has_names_only() {
        let p = &parse(&format!(r#"{{"mcpServers": {{"gozd": {HTTP}}}}}"#)).unwrap()[0];
        assert_eq!(p.headers["Authorization"], "Bearer abc");
        let shown = p.preview().to_string();
        assert!(shown.contains("Authorization") && !shown.contains("Bearer") && !shown.contains("abc"), "{shown}");
        let (cfg, secrets) = p.clone().into_entry().unwrap();
        assert_eq!((cfg.headers, secrets.headers["Authorization"].as_str()), (vec!["Authorization".to_string()], "Bearer abc"));
    }

    #[test]
    fn placeholders_unknown_keys_and_bad_names_are_reported_not_hidden() {
        let mut p = parse(r#"{"mcpServers": {"My Server": {"type": "http", "url": "https://x.example/m", "headers": {"Authorization": "Bearer ${GOZD_TOKEN}"}, "timeout": 30, "alwaysAllow": ["a"]}}}"#).unwrap().remove(0);
        p.check(&|_| false);
        assert_eq!(p.placeholders, ["Authorization"]);
        assert_eq!(p.ignored, ["alwaysAllow", "timeout"]);
        assert_eq!(p.suggested.as_deref(), Some("my-server"));
        assert!(p.problems.iter().any(|e| e.contains("the name is")), "{:?}", p.problems);
        assert!(!p.preview().to_string().contains("GOZD_TOKEN}"), "the value is not in the preview");
        assert!(!p.clone().into_entry().unwrap().0.headers.is_empty());
        let mut taken = parse(&format!(r#"{{"gozd": {HTTP}}}"#)).unwrap().remove(0);
        taken.check(&|n| n == "gozd");
        assert!(taken.problems[0].contains("exists"));
        let mut secret = parse(r#"{"g": {"url": "https://x.example/m?api_key=1"}}"#).unwrap().remove(0);
        secret.check(&|_| false);
        assert!(secret.problems[0].contains("put it in a header"), "{:?}", secret.problems);
        let mut local = parse(r#"{"g": {"url": "http://127.0.0.1:8080/mcp"}}"#).unwrap().remove(0);
        local.check(&|_| false);
        assert!(local.local && local.problems.is_empty(), "a local address ticks the box: {:?}", local.problems);
    }

    #[test]
    fn a_name_is_corrected_to_the_rule() {
        for (raw, want) in [("My Server", "my-server"), ("Files_2", "files-2"), ("9lives", "s9lives"), ("--x--", "x"), ("A".repeat(30).as_str(), &"a".repeat(20)), ("ü", "s")] {
            let got = corrected_name(raw);
            assert_eq!(got, want, "{raw}");
            assert!(valid_name(&got).is_ok(), "{got}");
        }
    }
}
