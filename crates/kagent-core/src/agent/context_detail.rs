//! The detail of the context view (context.md section 8): every part of a request broken into its items, and what exists but was
//! not sent. Made with the view from lengths; the only texts kept are short labels, scrubbed and on one line. The characters are
//! counted exactly as `part_chars` counts them, so the items of a part add up to it.

use std::collections::HashMap;

use serde_json::Value;

use super::context_view::ContextPart;
use super::recalled;
use super::system_text::{Section, SystemText};
use crate::context::{image_chars, reasoning_chars, request_indices, spec_chars};
use crate::protocol::{Message, Role, Via};
use crate::secrets::REMOVED;
use crate::skills::INDEX_NAMES_ONLY;
use crate::tool::ToolSpec;
use crate::tools::{group_of, is_mcp, MCP_PREFIX};
use crate::util::truncate_str;

mod leave;
mod types;
pub use types::{ContextDetail, Group, Item, Leave, LeaveKind, LeftOutEntry, More, NotSent, Shortened, UnsentTools};

/// The largest messages and calls that are listed one by one; the rest are `more`.
const LARGEST: usize = 10;
/// The characters of a label.
const LABEL_CHARS: usize = 80;
/// The keys of a tool's input whose string value names a call best, in this order.
const ARGUMENT_KEYS: [&str; 7] = ["path", "file", "command", "query", "url", "name", "pattern"];
/// What of a text is scrubbed to make its label (bytes).
const LABEL_SOURCE: usize = 4_000;
/// The framing a message costs (`context::message_chars`).
const FRAMING: usize = 16;

/// Where the messages of a request came from: the stored index of each (`usize::MAX`: the summary), how many stored messages the
/// summary covers, and the payloads section 4.3 shortened (the stored index, the characters left out).
#[derive(Debug, Clone, Default)]
pub(crate) struct Origin {
    pub index: Vec<usize>,
    pub upto: Option<usize>,
    pub shortened: Vec<(usize, u64)>,
}

impl Origin {
    /// `cut`: what `shorten_reporting` cut, by place in the request.
    pub fn of(stored: &[Message], upto: Option<usize>, len: usize, cut: Vec<(usize, usize)>) -> Self {
        let index = request_indices(stored, upto, len);
        let shortened = cut.into_iter().filter_map(|(at, left)| index.get(at).map(|i| (*i, left as u64))).collect();
        Self { index, upto, shortened }
    }
}

/// What a detail is made of: the request as the view counts it, the tools the session may use, and the redactor for labels.
pub(super) struct Input<'a> {
    pub system: &'a SystemText,
    pub tools: &'a [ToolSpec],
    pub messages: &'a [Message],
    pub head: usize,
    pub origin: &'a Origin,
    pub available: &'a [ToolSpec],
    pub clean: &'a dyn Fn(&str) -> String,
}

/// An item with its characters; the tokens come from the part later (`with_tokens`).
fn item(id: impl Into<String>, label: impl Into<String>, chars: usize) -> Item {
    Item { id: id.into(), label: label.into(), chars: chars as u64, ..Default::default() }
}

/// `text` scrubbed and on one line.
fn one_line(clean: &dyn Fn(&str) -> String, text: &str) -> String {
    clean(truncate_str(text, LABEL_SOURCE)).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn label(clean: &dyn Fn(&str) -> String, text: &str) -> String {
    match one_line(clean, text).chars().take(LABEL_CHARS).collect::<String>() {
        out if out.is_empty() => "(no text)".into(),
        out => out,
    }
}

/// The label of a call: its main argument as plain text; the input as JSON when it has no string. A path keeps its end.
fn call_label(clean: &dyn Fn(&str) -> String, input: &Value) -> String {
    fn text(v: &Value) -> Option<&str> {
        v.as_str().filter(|s| !s.trim().is_empty())
    }
    let known = ARGUMENT_KEYS.iter().find_map(|k| input.get(k).and_then(text)).map(|v| (None, v));
    let Some((key, value)) = known.or_else(|| input.as_object()?.iter().find_map(|(k, v)| text(v).map(|v| (Some(k), v)))) else {
        return label(clean, &input.to_string());
    };
    let line = one_line(clean, value);
    // Under any other key a secret may be given away by the name of the key only.
    if key.is_some_and(|k| !line.contains(REMOVED) && one_line(clean, &format!("{k}: {value}")).contains(REMOVED)) {
        return REMOVED.into();
    }
    let length = line.chars().count();
    if length > LABEL_CHARS && ["/", "~/", "./"].iter().any(|start| line.starts_with(start)) {
        return format!("...{}", line.chars().skip(length + 3 - LABEL_CHARS).collect::<String>());
    }
    label(clean, value)
}

/// The largest first; after `LARGEST` of them the rest are one `more`.
fn largest<T>(mut all: Vec<T>, chars: impl Fn(&T) -> usize) -> (Vec<T>, Option<More>) {
    all.sort_by_key(|t| std::cmp::Reverse(chars(t)));
    let rest = all.split_off(all.len().min(LARGEST));
    let more = (!rest.is_empty()).then(|| More { count: rest.len() as u64, chars: rest.iter().map(|t| chars(t) as u64).sum(), tokens: 0 });
    (all, more)
}

fn section_label(id: &str) -> &'static str {
    match id {
        "rules" => "Rules of KAgent",
        "date" => "Date",
        "skills" => "Skills index",
        "memory" => "Memory files",
        "codeGraph" => "Code graph rule",
        "job" => "Job (subagent)",
        "folder" => "Folder",
        "agentsMd" => "AGENTS.md",
        "suffix" => "Skill in use / Telegram",
        "planMode" => "Plan mode",
        "plan" => "Approved plan",
        "mark" => "Mark of the session",
        _ => "Other",
    }
}

/// The lines of the skills index: one child per skill, and the names listed without a description.
fn skills(text: &str) -> (Vec<Item>, Vec<String>) {
    let (mut children, mut names) = (Vec::new(), Vec::new());
    for line in text.split_inclusive('\n') {
        if let Some(rest) = line.strip_prefix("- ") {
            let name = rest.split_once(": ").map_or(rest.trim_end(), |(name, _)| name);
            children.push(item(name, name, line.len()));
        } else if let Some(rest) = line.strip_prefix(INDEX_NAMES_ONLY) {
            names = rest.trim_end().split(", ").map(str::to_string).collect();
            children.push(item("namesOnly", format!("names only: {}", names.len()), line.len()));
        }
    }
    (children, names)
}

fn system_items(system: &SystemText) -> (Vec<Item>, Vec<String>) {
    let (mut items, mut by_name): (Vec<Item>, Vec<String>) = (Vec::new(), Vec::new());
    let mut at = 0;
    for Section { id, len, children } in system.sections() {
        let text = &system[at..at + len];
        at += len;
        let pos = items.iter().position(|i| i.id == *id).unwrap_or_else(|| {
            items.push(item(*id, section_label(id), 0));
            items.len() - 1
        });
        let own = &mut items[pos];
        own.chars += *len as u64;
        own.children.extend(children.iter().map(|(name, len)| item(name.clone(), name.clone(), *len)));
        if *id == "skills" {
            let (lines, names) = skills(text);
            own.children.extend(lines);
            by_name.extend(names);
        }
        if *id == "agentsMd" && text.contains("(cut: AGENTS.md is longer)") {
            own.note = Some("cut at 4,000 characters".into());
        }
    }
    (items, by_name)
}

fn group_label(group: &str) -> String {
    group.strip_prefix(MCP_PREFIX).map_or_else(|| group.to_string(), |server| format!("MCP: {server}"))
}

/// The tools by group, in the order the groups first appear.
fn by_group<'a>(tools: impl Iterator<Item = &'a ToolSpec>) -> Vec<(&'static str, Vec<&'a ToolSpec>)> {
    let mut out: Vec<(&'static str, Vec<&ToolSpec>)> = Vec::new();
    for tool in tools {
        let group = group_of(&tool.name);
        match out.iter_mut().find(|(g, _)| *g == group) {
            Some((_, list)) => list.push(tool),
            None => out.push((group, vec![tool])),
        }
    }
    out
}

fn tool_items(tools: &[ToolSpec]) -> Vec<Item> {
    let mut items: Vec<Item> = by_group(tools.iter())
        .into_iter()
        .map(|(group, list)| {
            let mut children: Vec<Item> = list
                .iter()
                .map(|t| {
                    let short = if is_mcp(&t.name) { t.name.strip_prefix(group).map_or(t.name.as_str(), |rest| rest.trim_start_matches('_')) } else { &t.name };
                    item(t.name.clone(), short, spec_chars(t))
                })
                .collect();
            children.sort_by_key(|c| std::cmp::Reverse(c.chars));
            let mut own = item(group, group_label(group), 0);
            own.chars = children.iter().map(|c| c.chars).sum();
            own.count = Some(children.len() as u64);
            own.children = children;
            own
        })
        .collect();
    items.sort_by_key(|i| std::cmp::Reverse(i.chars));
    items
}

/// A tool call with its result.
struct Call<'a> {
    name: &'a str,
    input: Option<&'a Value>,
    chars: usize,
    index: Option<usize>,
    shortened: bool,
}

/// A message listed by itself: its characters, its stored index, its text.
type Listed<'a> = (usize, usize, &'a str);

/// An item of messages: how many, the largest of them, the rest.
fn listed(input: &Input, id: &str, name: &str, all: Vec<Listed>) -> Option<Item> {
    if all.is_empty() {
        return None;
    }
    let mut own = item(id, name, all.iter().map(|m| m.0).sum());
    own.count = Some(all.len() as u64);
    let (top, more) = largest(all, |m| m.0);
    own.children = top.into_iter().map(|(chars, index, text)| Item { index: Some(index), ..item(index.to_string(), label(input.clean, text), chars) }).collect();
    own.more = more;
    Some(own)
}

fn call_items(input: &Input, calls: Vec<Call>) -> Vec<Item> {
    let mut names: Vec<(&str, Vec<Call>)> = Vec::new();
    for call in calls {
        match names.iter_mut().find(|(n, _)| *n == call.name) {
            Some((_, list)) => list.push(call),
            None => names.push((call.name, vec![call])),
        }
    }
    let mut items: Vec<Item> = names
        .into_iter()
        .map(|(name, list)| {
            let mut own = item(name, name, list.iter().map(|c| c.chars).sum());
            own.count = Some(list.len() as u64);
            let (top, more) = largest(list, |c| c.chars);
            own.children = top
                .into_iter()
                .enumerate()
                .map(|(n, c)| {
                    // A result with no call has no argument: the name it stands under is all there is.
                    let shown = c.input.map_or_else(|| name.to_string(), |i| call_label(input.clean, i));
                    let mut child = item(format!("{name}:{n}"), shown, c.chars);
                    child.index = c.index;
                    child.note = c.shortened.then(|| "shortened".to_string());
                    child
                })
                .collect();
            own.more = more;
            own
        })
        .collect();
    items.sort_by_key(|i| std::cmp::Reverse(i.chars));
    items
}

pub(super) fn build(input: &Input) -> ContextDetail {
    let (system, skills_by_name) = system_items(input.system);
    let (mut owner, mut assistant, mut reports) = (Vec::new(), Vec::new(), Vec::new());
    let mut calls: Vec<Call> = Vec::new();
    let mut open: HashMap<&str, usize> = HashMap::new();
    let (mut summary, mut reasoning, mut thought) = (0, 0, 0u64);
    let (mut recalled_chars, mut entries, mut task, mut watch, mut other) = (0, Vec::new(), (0, 0u64), (0, 0u64), (0, 0u64));
    let cut: std::collections::HashSet<usize> = input.origin.shortened.iter().map(|(i, _)| *i).collect();
    for (at, m) in input.messages.iter().enumerate() {
        let index = input.origin.index.get(at).copied().unwrap_or(usize::MAX);
        if reasoning_chars(m) > 0 {
            reasoning += reasoning_chars(m);
            thought += 1;
        }
        let own = m.content.len() + FRAMING + m.images.iter().map(image_chars).sum::<usize>();
        if at < input.head {
            summary += own;
            continue;
        }
        match m.role {
            Role::Tool => {
                let found = m.tool_call_id.as_deref().and_then(|id| open.get(id).copied());
                let pos = found.unwrap_or_else(|| {
                    calls.push(Call { name: "other", input: None, chars: 0, index: None, shortened: false });
                    calls.len() - 1
                });
                let call = &mut calls[pos];
                call.chars += own;
                call.index = Some(index);
                call.shortened = cut.contains(&index);
            }
            Role::Assistant => {
                let only_calls = m.content.trim().is_empty() && !m.tool_calls.is_empty();
                assistant.push((own, index, if only_calls { "(tool call only)" } else { m.content.as_str() }));
                for c in &m.tool_calls {
                    open.insert(&c.id, calls.len());
                    calls.push(Call { name: &c.name, input: Some(&c.input), chars: c.name.len() + c.input.to_string().len() + FRAMING, index: Some(index), shortened: false });
                }
            }
            Role::User if m.via == Via::Note && recalled::is_recalled_note(m) => {
                recalled_chars += own;
                entries.extend(recalled::entries(m).into_iter().map(|(name, text)| item(name.clone(), name, text.len())));
            }
            Role::User if m.via == Via::Note && m.content.contains(super::task_file::NOTE_LEAD) => task = (task.0 + own, task.1 + 1),
            Role::User if m.via == Via::Note => other = (other.0 + own, other.1 + 1),
            Role::User if m.via == Via::Agent => reports.push((own, index, m.content.as_str())),
            Role::User if m.via == Via::Watch => watch = (watch.0 + own, watch.1 + 1),
            Role::User => owner.push((own, index, m.content.as_str())),
        }
    }
    let mut notes = Vec::new();
    if recalled_chars > 0 {
        notes.push(Item { count: Some(entries.len() as u64), children: entries, ..item("recalled", "Recalled memories", recalled_chars) });
    }
    let counted = |id: &str, name: &str, (chars, count): (usize, u64)| (chars > 0).then(|| Item { count: Some(count), ..item(id, name, chars) });
    notes.extend(counted("taskNote", "Task note", task));
    if !reports.is_empty() {
        let mut own = item("reports", "Reports of agents and tasks", reports.iter().map(|r| r.0).sum());
        own.count = Some(reports.len() as u64);
        own.children = reports.into_iter().map(|(chars, index, text)| Item { index: Some(index), ..item(index.to_string(), label(input.clean, text), chars) }).collect();
        notes.push(own);
    }
    notes.extend(counted("watch", "Screen watch", watch));
    notes.extend(counted("other", "Other notes", other));
    let first = input.origin.upto.unwrap_or(0);
    let summary = (summary > 0).then(|| Item { note: Some(format!("of the first {first} messages")), ..item("summary", "Summary", summary) });
    let messages = [listed(input, "owner", "Owner", owner), listed(input, "assistant", "Assistant", assistant)].into_iter().flatten().collect();
    let groups = [
        ("system", system),
        ("tools", tool_items(input.tools)),
        ("summary", summary.into_iter().collect()),
        ("messages", messages),
        ("toolIo", call_items(input, calls)),
        ("reasoning", (reasoning > 0).then(|| Item { count: Some(thought), ..item("reasoning", "Reasoning", reasoning) }).into_iter().collect()),
        ("notes", notes),
    ]
    .into_iter()
    .filter(|(_, items): &(_, Vec<Item>)| !items.is_empty())
    .map(|(part, items)| Group { part: part.into(), items })
    .collect();
    let declared: std::collections::HashSet<&str> = input.tools.iter().map(|t| t.name.as_str()).collect();
    let unsent = by_group(input.available.iter().filter(|t| !declared.contains(t.name.as_str())))
        .into_iter()
        .map(|(group, list)| UnsentTools { group: group.into(), count: list.len() as u64, chars: list.iter().map(|t| spec_chars(t) as u64).sum() })
        .collect();
    let shortened = Shortened { count: input.origin.shortened.len() as u64, chars: input.origin.shortened.iter().map(|(_, c)| c).sum() };
    ContextDetail { groups, not_sent: NotSent { tools: unsent, skills_by_name, shortened, ..Default::default() } }
}

/// Each of `chars` gets its share of `tokens` by its characters in `total`; when they are all of `total`, the rounding goes to the
/// largest, so they add up.
fn share(tokens: u64, total: u64, chars: &[u64]) -> Vec<u64> {
    let mut out: Vec<u64> = chars.iter().map(|c| (u128::from(tokens) * u128::from(*c)).checked_div(u128::from(total)).unwrap_or(0) as u64).collect();
    if chars.iter().sum::<u64>() == total {
        if let Some((at, _)) = chars.iter().enumerate().max_by_key(|(_, c)| **c) {
            out[at] += tokens.saturating_sub(out.iter().sum());
        }
    }
    out
}

fn spread(items: &mut [Item], more: Option<&mut More>, tokens: u64, total: u64) {
    let chars: Vec<u64> = items.iter().map(|i| i.chars).chain(more.as_ref().map(|m| m.chars)).collect();
    let shares = share(tokens, total, &chars);
    for (item, tokens) in items.iter_mut().zip(&shares) {
        item.tokens = *tokens;
        let (own, total) = (item.tokens, item.chars);
        spread(&mut item.children, item.more.as_mut(), own, total);
    }
    if let (Some(more), Some(tokens)) = (more, shares.last()) {
        more.tokens = *tokens;
    }
}

impl ContextDetail {
    /// The tokens of every item, from those of its part (an estimate by characters).
    pub(super) fn with_tokens(mut self, parts: &[ContextPart]) -> Self {
        for group in &mut self.groups {
            if let Some(part) = parts.iter().find(|p| p.id == group.part) {
                spread(&mut group.items, None, part.tokens, part.chars);
            }
        }
        self
    }
}

#[cfg(test)]
mod tests;
