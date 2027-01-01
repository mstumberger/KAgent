//! What the owner left out of one conversation (context.md section 10): tool groups, MCP servers, single tools, skills and recalled
//! memories. Saved in the meta; a tool or skill it hides is not declared to the model and is refused at execution
//! (`agent/left_out.rs`), a memory is not added by the daemon on its own (`agent/recalled.rs`).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::tools::{group_of, is_mcp, MCP_PREFIX};

/// The tools the loop needs: they are never left out, whatever a meta file says.
pub const PROTECTED_TOOLS: [&str; 5] = ["todo_write", "todo_read", "plan_exit", "ask_owner", "tool_search"];

/// As it is stored. A key this build does not know is skipped, so a file of a newer build neither hides the conversation nor loses the
/// lists it has; what the owner sends is read strictly (`ContextOffBody`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ContextOff {
    /// Groups of KAgent's own tools (`group_of`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_groups: Vec<String>,
    /// Names of MCP servers: the group `mcp__<server>`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mcp_servers: Vec<String>,
    /// Single tools by name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<String>,
    /// Memories by name, kept out of the automatic recall; the store and the memory tools are not touched.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub memories: Vec<String>,
}

/// The body of the owner's change: the same lists, and an unknown key is refused, so a typo is not taken for "nothing left out".
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct ContextOffBody {
    tool_groups: Vec<String>,
    mcp_servers: Vec<String>,
    tools: Vec<String>,
    skills: Vec<String>,
    memories: Vec<String>,
}

impl From<ContextOffBody> for ContextOff {
    fn from(b: ContextOffBody) -> Self {
        Self { tool_groups: b.tool_groups, mcp_servers: b.mcp_servers, tools: b.tools, skills: b.skills, memories: b.memories }
    }
}

fn add(to: &mut Vec<String>, more: &[String]) {
    let all: BTreeSet<String> = to.drain(..).chain(more.iter().cloned()).collect();
    to.extend(all);
}

impl ContextOff {
    pub fn is_empty(&self) -> bool {
        self.tool_groups.is_empty() && self.mcp_servers.is_empty() && self.tools.is_empty() && self.skills.is_empty() && self.memories.is_empty()
    }

    /// Whether a tool group or a tool is left out (skills do not count).
    pub fn hides_any_tool(&self) -> bool {
        !(self.tool_groups.is_empty() && self.mcp_servers.is_empty() && self.tools.is_empty())
    }

    /// Whether the tool `name` is left out.
    pub fn hides_tool(&self, name: &str) -> bool {
        if PROTECTED_TOOLS.contains(&name) {
            return false;
        }
        let group = group_of(name);
        self.tools.iter().any(|t| t == name)
            || if is_mcp(name) { group.strip_prefix(MCP_PREFIX).is_some_and(|server| self.mcp_servers.iter().any(|s| s == server)) } else { self.tool_groups.iter().any(|g| g == group) }
    }

    pub fn hides_skill(&self, name: &str) -> bool {
        self.skills.iter().any(|s| s == name)
    }

    pub fn hides_memory(&self, name: &str) -> bool {
        self.memories.iter().any(|m| m == name)
    }

    /// The groups something is left out of: what a child that cannot be held at execution must not hold.
    pub fn touched_groups(&self) -> BTreeSet<String> {
        let servers = self.mcp_servers.iter().map(|s| format!("{MCP_PREFIX}{s}"));
        let tools = self.tools.iter().map(|t| group_of(t).to_string());
        self.tool_groups.iter().cloned().chain(servers).chain(tools).collect()
    }

    /// This one and `other` together.
    pub fn join(&mut self, other: &ContextOff) {
        add(&mut self.tool_groups, &other.tool_groups);
        add(&mut self.mcp_servers, &other.mcp_servers);
        add(&mut self.tools, &other.tools);
        add(&mut self.skills, &other.skills);
        add(&mut self.memories, &other.memories);
    }

    /// Each list in order and each name once.
    pub fn normalized(&self) -> ContextOff {
        let mut out = ContextOff::default();
        out.join(self);
        out
    }

    /// Why this may not be saved: it names what the loop needs.
    pub fn protected(&self) -> Option<String> {
        if let Some(tool) = self.tools.iter().find(|t| PROTECTED_TOOLS.contains(&t.as_str())) {
            return Some(format!("tool '{tool}' cannot be left out: the loop needs it"));
        }
        self.tool_groups.iter().find_map(|group| {
            let held: Vec<&str> = PROTECTED_TOOLS.iter().copied().filter(|t| group_of(t) == group).collect();
            (!held.is_empty()).then(|| format!("group '{group}' cannot be left out: it holds {}, which the loop needs; leave its other tools out one by one", held.join(", ")))
        })
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;
    use crate::session::fork::fork_meta;
    use crate::session::{SessionMeta, SessionOrigin, SessionStore};

    fn some() -> ContextOff {
        ContextOff { tool_groups: vec!["web".into()], mcp_servers: vec!["docs".into()], tools: vec!["shell".into()], skills: vec!["alpha".into()], memories: vec!["vault".into()] }
    }

    #[test]
    fn a_group_a_server_and_a_tool_hide_their_tools_and_nothing_else() {
        let off = some();
        for name in ["web_fetch", "web_search", "shell", "mcp__docs__search"] {
            assert!(off.hides_tool(name), "{name}");
        }
        for name in ["read_file", "mcp__other__search", "load_skill"] {
            assert!(!off.hides_tool(name), "{name}");
        }
        assert!(off.hides_skill("alpha") && !off.hides_skill("beta"));
        assert!(off.hides_memory("vault") && !off.hides_memory("printer"));
        assert_eq!(off.touched_groups().into_iter().collect::<Vec<_>>(), ["mcp__docs", "shell", "web"]);
        assert!(ContextOff { skills: vec!["a".into()], ..Default::default() }.touched_groups().is_empty());
    }

    #[test]
    fn what_the_loop_needs_is_never_hidden_and_never_saved() {
        let off = ContextOff { tool_groups: vec!["agent".into()], tools: vec!["ask_owner".into()], ..Default::default() };
        for name in PROTECTED_TOOLS {
            assert!(!off.hides_tool(name), "{name}");
        }
        assert!(off.hides_tool("agent_run"), "the rest of the group");
        assert!(off.protected().unwrap().contains("ask_owner"));
        assert!(ContextOff { tool_groups: vec!["agent".into()], ..Default::default() }.protected().unwrap().contains("group 'agent'"));
        assert_eq!(some().protected(), None);
    }

    #[test]
    fn the_names_are_camel_case_and_only_a_body_refuses_an_unknown_key() {
        assert_eq!(serde_json::to_string(&ContextOff::default()).unwrap(), "{}");
        let text = serde_json::to_string(&some()).unwrap();
        assert!(text.contains("\"toolGroups\"") && text.contains("\"mcpServers\""), "{text}");
        assert_eq!(serde_json::from_str::<ContextOff>(&text).unwrap(), some());
        assert_eq!(ContextOff::from(serde_json::from_str::<ContextOffBody>(&text).unwrap()), some());
        let newer = r#"{"tools":["shell"],"pictures":["cat"]}"#;
        assert!(serde_json::from_str::<ContextOffBody>(newer).is_err());
        assert_eq!(serde_json::from_str::<ContextOff>(newer).unwrap(), ContextOff { tools: vec!["shell".into()], ..Default::default() });
    }

    #[tokio::test]
    async fn it_is_saved_with_the_conversation_and_copied_by_a_fork() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path()).unwrap();
        let mut meta = store.create("t").await.unwrap();
        assert!(!serde_json::to_string(&meta).unwrap().contains("contextOff"), "nothing left out, no key: an old file is the same");
        meta.context_off = Some(some());
        store.save_meta(&meta).await.unwrap();
        let loaded: SessionMeta = SessionStore::new(dir.path()).unwrap().meta(&meta.id).await.unwrap();
        assert_eq!(loaded.context_off, Some(some()), "after a restart");
        assert_eq!(fork_meta(&loaded, "f".into(), "fork", 0, 0).context_off, Some(some()));
        assert_eq!(fork_meta(&SessionMeta::new("s".into(), "t", SessionOrigin::Chat, None, Utc::now()), "f".into(), "fork", 0, 0).context_off, None);
    }
}
