//! What of the detail can be left out of the conversation (context.md section 8): each such item carries the kind and the name the
//! route of section 10 takes, and what is left out already is listed, so it can be put back. The loop's own tools carry nothing.

use super::types::{ContextDetail, Item, Leave, LeaveKind, LeftOutEntry};
use crate::session::context_off::{ContextOff, PROTECTED_TOOLS};
use crate::tools::MCP_PREFIX;

fn leave(kind: LeaveKind, name: &str) -> Option<Leave> {
    Some(Leave { kind, name: name.into() })
}

/// A group of the `tools` part (its id is the group) and its tools.
fn tool_group(item: &mut Item) {
    item.leave = match item.id.strip_prefix(MCP_PREFIX) {
        Some(server) => leave(LeaveKind::McpServer, server),
        None if ContextOff { tool_groups: vec![item.id.clone()], ..Default::default() }.protected().is_none() => leave(LeaveKind::ToolGroup, &item.id),
        None => None,
    };
    for tool in &mut item.children {
        tool.leave = leave(LeaveKind::Tool, &tool.id).filter(|_| !PROTECTED_TOOLS.contains(&tool.id.as_str()));
    }
}

/// The conversation's own list, one entry per name.
fn entries(off: &ContextOff) -> Vec<LeftOutEntry> {
    let of = |kind: LeaveKind, names: &[String]| names.iter().map(move |name| LeftOutEntry { kind, name: name.clone(), label: if kind == LeaveKind::McpServer { format!("MCP: {name}") } else { name.clone() } }).collect::<Vec<_>>();
    [of(LeaveKind::ToolGroup, &off.tool_groups), of(LeaveKind::McpServer, &off.mcp_servers), of(LeaveKind::Tool, &off.tools), of(LeaveKind::Skill, &off.skills), of(LeaveKind::Memory, &off.memories)].concat()
}

impl ContextDetail {
    /// `own`: what this conversation leaves out itself (a parent's list cannot be changed from a child).
    pub(in crate::agent) fn with_leave(mut self, own: &ContextOff) -> Self {
        for group in &mut self.groups {
            for item in &mut group.items {
                match (group.part.as_str(), item.id.as_str()) {
                    ("tools", _) => tool_group(item),
                    ("system", "skills") => item.children.iter_mut().filter(|c| c.id != "namesOnly").for_each(|c| c.leave = leave(LeaveKind::Skill, &c.id)),
                    ("notes", "recalled") => item.children.iter_mut().for_each(|c| c.leave = leave(LeaveKind::Memory, &c.id)),
                    _ => {}
                }
            }
        }
        self.not_sent.left_out = entries(own);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::context_detail::Group;

    fn item(id: &str, children: &[&str]) -> Item {
        Item { id: id.into(), label: id.into(), children: children.iter().map(|c| Item { id: (*c).into(), ..Default::default() }).collect(), ..Default::default() }
    }

    /// Every item's `leave` as `path=kind:name`.
    fn marked(d: &ContextDetail) -> Vec<String> {
        let say = |path: String, l: &Option<Leave>| l.as_ref().map(|l| format!("{path}={}:{}", serde_json::to_value(l.kind).unwrap().as_str().unwrap(), l.name));
        let mut out = Vec::new();
        for i in d.groups.iter().flat_map(|g| &g.items) {
            out.extend(say(i.id.clone(), &i.leave));
            out.extend(i.children.iter().filter_map(|c| say(format!("{}/{}", i.id, c.id), &c.leave)));
        }
        out
    }

    #[test]
    fn what_can_be_left_out_carries_its_kind_and_name_and_the_loops_tools_carry_none() {
        let group = |part: &str, items| Group { part: part.into(), items };
        let detail = ContextDetail {
            groups: vec![
                group("system", vec![item("rules", &[]), item("memory", &["user.md"]), item("skills", &["tea", "namesOnly"])]),
                group("tools", vec![item("agent", &["ask_owner", "todo_write", "agent_run"]), item("web", &["web_fetch"]), item("mcp__docs", &["mcp__docs__search"])]),
                group("messages", vec![item("owner", &["3"])]),
                group("toolIo", vec![item("shell", &["shell:0"])]),
                group("notes", vec![item("recalled", &["printer"]), item("reports", &["7"])]),
            ],
            ..Default::default()
        };
        let got = detail.with_leave(&ContextOff::default());
        assert_eq!(
            marked(&got),
            [
                "skills/tea=skill:tea",
                "agent/agent_run=tool:agent_run",
                "web=toolGroup:web",
                "web/web_fetch=tool:web_fetch",
                "mcp__docs=mcpServer:docs",
                "mcp__docs/mcp__docs__search=tool:mcp__docs__search",
                "recalled/printer=memory:printer",
            ]
        );
        assert!(got.not_sent.left_out.is_empty() && !serde_json::to_string(&got.not_sent).unwrap().contains("leftOut"));
    }

    #[test]
    fn what_is_left_out_is_listed_as_the_conversation_saved_it() {
        let off = ContextOff { tool_groups: vec!["web".into()], mcp_servers: vec!["docs".into()], tools: vec!["shell".into()], skills: vec!["tea".into()], memories: vec!["printer".into()] };
        let listed = ContextDetail::default().with_leave(&off).not_sent;
        assert_eq!(
            serde_json::to_value(&listed).unwrap()["leftOut"],
            serde_json::json!([
                {"kind": "toolGroup", "name": "web", "label": "web"},
                {"kind": "mcpServer", "name": "docs", "label": "MCP: docs"},
                {"kind": "tool", "name": "shell", "label": "shell"},
                {"kind": "skill", "name": "tea", "label": "tea"},
                {"kind": "memory", "name": "printer", "label": "printer"},
            ])
        );
    }
}
