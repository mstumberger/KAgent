//! Fewer tools in front of the model (agent-loop.md section D): the core set that is always declared in `core` mode, and
//! `tool_search`, which finds the other tools by words and declares them for the rest of the conversation (until a compaction).
//! The search itself (`rank`) is a pure function of the specs; the tool only reaches the agent through `SearchAccess`.

use std::sync::{Arc, OnceLock, Weak};

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::agent::Agent;
use crate::tool::{Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry, ToolSpec};

/// The tools declared in every request of `core` mode (agent-loop.md D.1), one reason each in the spec.
pub const CORE_TOOLS: [&str; 13] = [
    "system_info", "doctor", "read_file", "list_dir", "search_files", "shell", "journal", "todo_write", "todo_read", "load_skill", "memory_search", "settings", "tool_search",
];

/// The tool of this module: never offered to the live voice model, which has its own set.
pub const TOOL_NAME: &str = "tool_search";
/// Matches returned unless the call says otherwise, and the most it may ask for.
pub const DEFAULT_LIMIT: usize = 8;
pub const MAX_LIMIT: usize = 12;

/// One match of `rank`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub name: String,
    pub group: &'static str,
    pub score: u32,
    /// The first sentence of the description.
    pub line: String,
}

/// The first sentence of a description (at most 120 characters).
fn first_sentence(text: &str) -> String {
    let text = text.trim();
    let end = text.find(". ").map_or(text.len(), |i| i + 1);
    crate::util::truncate_str(&text[..end], 120).trim_end().to_string()
}

/// Lower-case words of 2 characters or more, a plural `s` stripped (`files` finds `file`).
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .map(|w| if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") { w[..w.len() - 1].to_string() } else { w.to_string() })
        .collect()
}

/// The tools of `specs` that match the words of `query`, best first (agent-loop.md D.2). Pure: the score of a word is 6 when
/// it equals a part of the name, 4 when the name contains it, 3 for the group, 1 per description word that equals it (at most
/// 3); a tool that matches no word is left out; ties keep the order of `specs`. A query that is a tool's exact name puts
/// that tool first.
pub fn rank(query: &str, specs: &[ToolSpec], limit: usize) -> Vec<Hit> {
    let wanted = words(query);
    let exact = query.trim().to_lowercase();
    let mut hits: Vec<(usize, Hit)> = Vec::new();
    for (i, spec) in specs.iter().enumerate() {
        let name = spec.name.to_lowercase();
        let group = crate::tools::group_of(&spec.name);
        let parts: Vec<String> = name.split('_').flat_map(|p| words(p)).collect();
        let described = words(&spec.description);
        let mut score = 0u32;
        for w in &wanted {
            if parts.iter().any(|p| p == w) {
                score += 6;
            } else if name.contains(w.as_str()) {
                score += 4;
            }
            if group.to_lowercase() == *w {
                score += 3;
            }
            score += described.iter().filter(|d| *d == w).count().min(3) as u32;
        }
        if name == exact {
            score += 1000;
        }
        if score > 0 {
            hits.push((i, Hit { name: spec.name.clone(), group, score, line: first_sentence(&spec.description) }));
        }
    }
    hits.sort_by(|(ia, a), (ib, b)| b.score.cmp(&a.score).then(ia.cmp(ib)));
    hits.into_iter().take(limit).map(|(_, h)| h).collect()
}

/// `group (n tools)` lines, in the order the groups first appear.
pub fn groups_line(specs: &[ToolSpec]) -> String {
    let mut groups: Vec<(&'static str, usize)> = Vec::new();
    for s in specs {
        let g = crate::tools::group_of(&s.name);
        match groups.iter_mut().find(|(name, _)| *name == g) {
            Some((_, n)) => *n += 1,
            None => groups.push((g, 1)),
        }
    }
    groups.iter().map(|(g, n)| format!("{g} ({n})")).collect::<Vec<_>>().join(", ")
}

/// How the tool reaches the agent: the daemon creates the handle before its registry, registers the tool, attaches the agent
/// once it exists.
#[derive(Clone, Default)]
pub struct SearchAccess(Arc<OnceLock<Weak<Agent>>>);

impl SearchAccess {
    pub fn attach(&self, agent: &Arc<Agent>) {
        let _ = self.0.set(Arc::downgrade(agent));
    }

    pub fn register(&self, registry: &mut ToolRegistry) {
        registry.register(Arc::new(ToolSearch::new(self.clone())));
    }

    fn agent(&self) -> anyhow::Result<Arc<Agent>> {
        self.0.get().and_then(Weak::upgrade).ok_or_else(|| anyhow::anyhow!("tool_search is not available: the agent is not attached"))
    }
}

const DESCRIPTION: &str = "Find tools by words and declare them for the rest of this conversation. Use it when you need a tool that is not declared (the prompt lists the names of the others): give two or three words (\"calendar event\", \"package install\", \"router block\"). It returns up to `limit` tool names with one line each, and they can be called from your next step. A name you already know can also be called by that exact name. An empty query lists the groups.";

pub struct ToolSearch {
    contract: ToolContract,
    access: SearchAccess,
}

impl ToolSearch {
    pub fn new(access: SearchAccess) -> Self {
        let mut contract = ToolContract::read_only(
            TOOL_NAME,
            DESCRIPTION,
            json!({"type":"object","properties":{
                "query":{"type":"string","description":"two or three words that say what the tool does; empty: list the groups"},
                "limit":{"type":"integer","description":"at most this many tools (default 8, at most 12)"}
            }}),
        );
        contract.default_timeout_ms = 5_000;
        contract.keep_whole = true;
        Self { contract, access }
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Args {
    #[serde(default)]
    query: String,
    #[serde(default)]
    limit: Option<usize>,
}

#[async_trait]
impl Tool for ToolSearch {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let Ok(args) = serde_json::from_value::<Args>(if input.is_null() { json!({}) } else { input }) else {
            return Ok(ToolOutput::error("tool_search takes `query` (words) and `limit` (a number)"));
        };
        let agent = match self.access.agent() {
            Ok(agent) => agent,
            Err(e) => return Ok(ToolOutput::error(e.to_string())),
        };
        let specs = agent.tools_for_search(&ctx.session_id);
        if args.query.trim().is_empty() {
            return Ok(ToolOutput::ok(format!("Tool groups: {}. Search with words, for example `calendar`, `package`, `router`.", groups_line(&specs))));
        }
        let hits = rank(&args.query, &specs, args.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT));
        if hits.is_empty() {
            return Ok(ToolOutput::ok(format!("No tool matches \"{}\". Tool groups: {}. Try other words.", args.query.trim(), groups_line(&specs))));
        }
        agent.mark_found(&ctx.session_id, hits.iter().map(|h| h.name.clone()));
        let lines: Vec<String> = hits.iter().map(|h| format!("- {} ({}): {}", h.name, h.group, h.line)).collect();
        Ok(ToolOutput::ok(format!("{} tools found and declared from your next step:\n{}", hits.len(), lines.join("\n"))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(name: &str, description: &str) -> ToolSpec {
        ToolSpec { name: name.into(), description: description.into(), input_schema: json!({"type": "object"}) }
    }

    fn specs() -> Vec<ToolSpec> {
        vec![
            spec("calendar_events", "List the events of the owner's calendar. Reads Google Calendar."),
            spec("calendar_change", "Add, move or delete a calendar event."),
            spec("package", "Search, install or remove a package with the distro's package manager."),
            spec("systemd", "Status, start, stop or restart a service unit."),
            spec("router_block_ip", "Block an address on the router."),
        ]
    }

    #[test]
    fn the_name_beats_the_description_and_the_order_breaks_ties() {
        let hits = rank("calendar event", &specs(), 8);
        assert_eq!(hits.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), vec!["calendar_events", "calendar_change"]);
        assert_eq!(rank("install package", &specs(), 8)[0].name, "package");
        assert_eq!(rank("restart a service", &specs(), 8)[0].name, "systemd", "the description's words count");
    }

    #[test]
    fn a_plural_and_an_exact_name_are_found() {
        assert_eq!(rank("packages", &specs(), 8)[0].name, "package");
        assert_eq!(rank("router_block_ip calendar", &specs(), 8)[0].name, "router_block_ip", "an exact name goes first");
        assert!(rank("zzz", &specs(), 8).is_empty() && rank("", &specs(), 8).is_empty());
    }

    #[test]
    fn the_limit_cuts_and_the_line_is_the_first_sentence() {
        assert_eq!(rank("calendar", &specs(), 1).len(), 1);
        assert_eq!(rank("calendar", &specs(), 8)[1].line, "Add, move or delete a calendar event.");
        assert_eq!(rank("events", &specs(), 8)[0].line, "List the events of the owner's calendar.");
    }

    #[test]
    fn the_core_set_has_no_duplicate() {
        let mut names = CORE_TOOLS.to_vec();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), CORE_TOOLS.len());
        assert!(CORE_TOOLS.contains(&TOOL_NAME));
    }
}
