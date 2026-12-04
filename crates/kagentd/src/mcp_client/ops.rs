//! What the page and the command line do beyond the plain add (mcp-client.md section 8.4): paste a config, switch on tools in bulk.
//! Every change is the owner's, through the routes.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{json, Value};

use super::paste::{self, Pasted};
use super::{untrusted, Mcp};

/// Which tools a bulk switch-on takes.
#[derive(Debug, Clone, PartialEq)]
pub enum Enable {
    All,
    /// The ones the server itself hints are read-only: its claim, so the owner confirms the list.
    ReadOnlyHinted,
    Named(Vec<String>),
}

impl Enable {
    pub fn from_value(v: &Value) -> Result<Self, String> {
        match v {
            Value::String(s) if s == "all" => Ok(Self::All),
            Value::String(s) if s == "read-only-hinted" => Ok(Self::ReadOnlyHinted),
            Value::Array(a) => Ok(Self::Named(a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())),
            _ => Err("enable is \"all\", \"read-only-hinted\" or a list of tool names".into()),
        }
    }
}

impl Mcp {
    /// The header values of a saved server (for its Test; they go nowhere else).
    pub fn header_values(&self, name: &str) -> BTreeMap<String, String> {
        super::config::load_secrets(&self.deps.secret_path).remove(name).unwrap_or_default().headers
    }

    /// The servers of a pasted text with their problems, as the page previews them. `rename` maps a pasted name to the one to add.
    pub fn paste_preview(&self, text: &str, rename: &BTreeMap<String, String>) -> Result<Vec<Pasted>, String> {
        let mut servers = paste::parse(text)?;
        let taken = |name: &str| self.server_config(name).is_some();
        let mut seen: Vec<String> = Vec::new();
        for p in &mut servers {
            if let Some(new) = rename.get(&p.original) {
                p.name = new.clone();
            }
            let in_paste = seen.contains(&p.name);
            p.check(&|n| taken(n) || in_paste);
            seen.push(p.name.clone());
        }
        Ok(servers)
    }

    pub fn paste_view(&self, servers: &[Pasted]) -> Value {
        let problems = servers.iter().any(|p| !p.problems.is_empty());
        let placeholders = servers.iter().any(|p| !p.placeholders.is_empty());
        json!({"ok": !problems && !placeholders && !servers.is_empty(), "servers": servers.iter().map(Pasted::preview).collect::<Vec<_>>()})
    }

    /// Add every server of the paste, or none: a problem or a placeholder left refuses the whole.
    pub async fn paste_confirm(self: &Arc<Self>, text: &str, rename: &BTreeMap<String, String>) -> Result<Vec<String>, String> {
        let servers = self.paste_preview(text, rename)?;
        self.add_checked(servers).await
    }

    /// The checks of an entry that came from somewhere else (a paste, another agent's file), as the add makes them.
    pub fn check_pasted(&self, p: &mut Pasted) {
        p.check(&|n| self.server_config(n).is_some());
    }

    /// Add every server of a list that was previewed, or none: a problem or a placeholder left refuses the whole. Every tool is off.
    pub async fn add_checked(self: &Arc<Self>, servers: Vec<Pasted>) -> Result<Vec<String>, String> {
        if servers.is_empty() {
            return Err("there is no server in it".into());
        }
        for p in &servers {
            if let Some(why) = p.problems.first() {
                return Err(format!("{}: {why}", p.original));
            }
            if !p.placeholders.is_empty() {
                return Err(format!("{}: the value of {} contains a placeholder (${{...}}): replace it with the value; KAgent expands nothing", p.original, p.placeholders.join(", ")));
            }
        }
        let mut added = Vec::new();
        for p in servers {
            let (cfg, secrets) = p.into_entry()?;
            let name = cfg.name.clone();
            self.add(cfg, secrets).await.map_err(|e| format!("{name}: {e}"))?;
            added.push(name);
        }
        Ok(added)
    }

    /// Switch tools on (and off) in bulk. It accepts what each tool says now, like the switch of one tool, and marks NONE of them
    /// read-only: that stays the owner's mark per tool. `dry_run` only lists what would change.
    pub fn bulk_tools(&self, server: &str, enable: Option<&Enable>, disable: &[String], dry_run: bool) -> Result<Vec<Value>, String> {
        let cfg = self.server_config(server).ok_or_else(|| format!("no MCP server '{server}'"))?;
        let listed = self.listed(server);
        let on = |name: &str| listed.iter().any(|t| t.remote.name == name) && cfg.tools.get(name).is_some_and(|p| p.enabled && listed.iter().any(|t| t.remote.name == name && t.hash == p.accepted));
        let mut plan: Vec<(String, bool)> = Vec::new();
        match enable {
            Some(Enable::Named(names)) => {
                for n in names {
                    let t = listed.iter().find(|t| t.remote.name == *n).ok_or_else(|| format!("'{server}' lists no tool '{n}' now"))?;
                    if let Some(why) = &t.refused {
                        return Err(format!("the tool {n} cannot be offered: {why}"));
                    }
                    plan.push((n.clone(), true));
                }
            }
            Some(which) => {
                for t in listed.iter().filter(|t| t.refused.is_none()) {
                    if *which == Enable::All || t.remote.read_only_hint == Some(true) {
                        plan.push((t.remote.name.clone(), true));
                    }
                }
            }
            None => {}
        }
        for n in disable {
            if !listed.iter().any(|t| t.remote.name == *n) && !cfg.tools.contains_key(n) {
                return Err(format!("'{server}' lists no tool '{n}' now"));
            }
            plan.push((n.clone(), false));
        }
        plan.retain(|(n, enable)| on(n) != *enable);
        let mut changed = Vec::new();
        for (name, enable) in plan {
            let tool = listed.iter().find(|t| t.remote.name == name);
            let first = tool.map(|t| untrusted::line(t.remote.description.lines().next().unwrap_or(""), 120)).unwrap_or_default();
            changed.push(json!({"name": name, "action": if enable { "enable" } else { "disable" }, "description": self.redact(&first), "readOnlyHint": tool.and_then(|t| t.remote.read_only_hint)}));
            if !dry_run {
                self.set_tool(server, &name, Some(enable), None)?;
            }
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::super::http_fake::Style;
    use super::super::http_tests::up;
    use super::super::tests::{fast, rig};
    use super::*;

    #[tokio::test]
    async fn the_bulk_buttons_switch_on_what_they_list_and_mark_nothing_read_only() {
        let (r, _fake) = up(Style::Json, fast()).await;
        r.mcp.ensure_running("gozd").await.unwrap();
        let dry = r.mcp.bulk_tools("gozd", Some(&Enable::ReadOnlyHinted), &[], true).unwrap();
        assert_eq!(dry.iter().map(|c| c["name"].as_str().unwrap()).collect::<Vec<_>>(), ["echo"], "only the hinted one");
        assert_eq!((dry[0]["description"].as_str(), dry[0]["readOnlyHint"].clone()), (Some("Echoes the text."), json!(true)));
        assert!(r.mcp.server_config("gozd").unwrap().tools.is_empty(), "a dry run changes nothing");
        r.mcp.bulk_tools("gozd", Some(&Enable::ReadOnlyHinted), &[], false).unwrap();
        let after = r.mcp.server_config("gozd").unwrap();
        assert!(after.tools["echo"].enabled && !after.tools["echo"].read_only && !after.tools["echo"].accepted.is_empty());
        let all = r.mcp.bulk_tools("gozd", Some(&Enable::All), &[], false).unwrap();
        assert_eq!(all.len(), 3, "echo was on already: only the others change");
        let cfg = r.mcp.server_config("gozd").unwrap();
        assert_eq!(cfg.tools.len(), 4);
        assert!(cfg.tools.values().all(|t| t.enabled && !t.read_only), "none is marked read-only by a bulk switch");
        assert!(r.mcp.bulk_tools("gozd", None, &["nope".into()], false).is_err());
        let off = r.mcp.bulk_tools("gozd", Some(&Enable::Named(vec![])), &["drop".into()], false).unwrap();
        assert_eq!(off[0]["action"], "disable");
        assert!(!r.mcp.server_config("gozd").unwrap().tools["drop"].enabled);
        assert!(r.mcp.bulk_tools("gozd", Some(&Enable::Named(vec!["zzz".into()])), &[], false).is_err());
    }

    #[tokio::test]
    async fn a_paste_adds_nothing_until_confirmed_and_not_while_a_placeholder_is_left() {
        let r = rig(vec![]);
        let text = r#"{"mcpServers": {"gozd": {"type": "http", "url": "http://127.0.0.1:9/mcp", "headers": {"Authorization": "Bearer ${TOKEN}"}}}}"#;
        let shown = r.mcp.paste_view(&r.mcp.paste_preview(text, &BTreeMap::new()).unwrap());
        assert_eq!((shown["ok"].clone(), shown["servers"][0]["placeholders"].clone()), (json!(false), json!(["Authorization"])));
        assert!(r.mcp.server_config("gozd").is_none(), "a preview adds nothing");
        assert!(r.mcp.paste_confirm(text, &BTreeMap::new()).await.unwrap_err().contains("placeholder"));
        let fixed = text.replace("${TOKEN}", "abc123");
        let bad_name = fixed.replace("\"gozd\"", "\"My Gozd\"");
        let err = r.mcp.paste_confirm(&bad_name, &BTreeMap::new()).await.unwrap_err();
        assert!(err.contains("the name is"), "{err}");
        let added = r.mcp.paste_confirm(&bad_name, &BTreeMap::from([("My Gozd".to_string(), "my-gozd".to_string())])).await.unwrap();
        assert_eq!(added, ["my-gozd"]);
        let cfg = r.mcp.server_config("my-gozd").unwrap();
        assert!(cfg.local && cfg.enabled && cfg.tools.is_empty());
        assert!(!std::fs::read_to_string(&r.mcp.deps.config_path).unwrap().contains("abc123"), "the value is not in mcp.json");
        assert_eq!(super::super::config::load_secrets(&r.mcp.deps.secret_path)["my-gozd"].headers["Authorization"], "Bearer abc123");
        assert!(r.mcp.paste_confirm(&fixed.replace("gozd", "my-gozd"), &BTreeMap::new()).await.unwrap_err().contains("exists"));
        r.mcp.stop("my-gozd", super::super::State::Off).await;
    }
}
