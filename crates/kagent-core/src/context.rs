//! Building the provider-visible history: repair (every tool call has exactly one
//! result) and trimming to the model's context window.

use std::collections::HashMap;

use crate::protocol::{Message, Role, ToolCall};

pub mod shorten;

/// Rough chars-per-token used for budgeting. Deliberately low (real text is ~4) so the
/// estimate errs on the safe side for code, JSON and non-English text.
pub const CHARS_PER_TOKEN: usize = 3;

/// What a call without a result says in a request (the daemon died in the middle of a turn).
pub(crate) const NO_RESULT: &str = "no result recorded (interrupted)";

/// Repair history before sending it: drop tool results whose call is missing and add
/// synthetic results for calls without one (e.g. the daemon died mid-turn).
pub fn sanitize_history(messages: &[Message]) -> Vec<Message> {
    let plan = sanitize_plan(messages);
    plan.iter().map(|(i, missing)| missing.map_or_else(|| messages[*i].clone(), |call| Message::tool_result(call, NO_RESULT, true))).collect()
}

/// What `sanitize_history` makes of `messages`, without copying any: for each message of the result the stored message it is,
/// or for a synthetic result the assistant's message and the call that has none.
fn sanitize_plan(messages: &[Message]) -> Vec<(usize, Option<&ToolCall>)> {
    let mut out = Vec::with_capacity(messages.len());
    let mut i = 0;
    while i < messages.len() {
        let m = &messages[i];
        match m.role {
            Role::Tool => {} // orphan; results are emitted with their assistant message
            Role::User => out.push((i, None)),
            Role::Assistant => {
                out.push((i, None));
                let mut j = i + 1;
                let mut seen = HashMap::new();
                while j < messages.len() && messages[j].role == Role::Tool {
                    if let Some(id) = &messages[j].tool_call_id {
                        seen.insert(id.as_str(), j);
                    }
                    j += 1;
                }
                for call in &m.tool_calls {
                    out.push(seen.remove(call.id.as_str()).map_or((i, Some(call)), |at| (at, None)));
                }
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// The stored index of each of the `len` messages `request_history` made of `stored`, in their order. `upto` is the summary's, when
/// there is one: its message stands for no stored message (`usize::MAX`). Trimming drops the oldest messages after it.
pub(crate) fn request_indices(stored: &[Message], upto: Option<usize>, len: usize) -> Vec<usize> {
    let from = upto.unwrap_or(0).min(stored.len());
    let mut out: Vec<usize> = upto.map(|_| usize::MAX).into_iter().collect();
    let head = out.len();
    out.extend(sanitize_plan(&stored[from..]).into_iter().map(|(i, _)| from + i));
    out.drain(head..head + out.len().saturating_sub(len));
    out
}

pub(crate) fn message_chars(m: &Message) -> usize {
    m.content.len()
        + m.tool_calls.iter().map(|c| c.name.len() + c.input.to_string().len() + 16).sum::<usize>()
        + 16
        + m.images.iter().map(image_chars).sum::<usize>()
        + reasoning_chars(m)
}

/// What a message replays of the provider's state (thinking blocks): sent with every request that carries it (context.md section 1).
pub(crate) fn reasoning_chars(m: &Message) -> usize {
    m.provider_state.as_ref().map_or(0, |s| s.to_string().len()) + m.reasoning.as_ref().map_or(0, String::len)
}

/// What an image costs in the estimate: about one token per 750 pixels (at most 1600), and a
/// token is `CHARS_PER_TOKEN` characters. An image already described is counted as its note.
pub(crate) fn image_chars(image: &crate::protocol::ImageRef) -> usize {
    let tokens = ((u64::from(image.width) * u64::from(image.height)) / 750).min(1_600) as usize;
    tokens * CHARS_PER_TOKEN
}

/// Token budget left for history once the system prompt, tool specs and the reply are
/// reserved. `context_tokens == 0` means unknown: no trimming.
pub fn history_budget_tokens(context_tokens: usize, max_output: usize, system_chars: usize, tools_chars: usize) -> usize {
    if context_tokens == 0 {
        return usize::MAX;
    }
    let prompt = (system_chars + tools_chars) / CHARS_PER_TOKEN;
    // Keep 10% headroom for estimation error and provider framing.
    let room = context_tokens * 9 / 10;
    let budget = room.saturating_sub(max_output + prompt);
    if budget > 0 {
        return budget;
    }
    // Only when the whole output limit leaves nothing (a window that is known, 65,536, next to a limit that was not, 128,000: every
    // request was cut to the last message) the reply reserves at most a quarter of the window (local-models.md section 13E.2).
    room.saturating_sub(max_output.min(context_tokens / 4) + prompt)
}

/// Drop the oldest messages until the rest fits the budget. Cuts only at a user
/// message, so an assistant tool call is never separated from its results. The most
/// recent user message is always kept. Returns the kept messages and how many were
/// dropped; when something was dropped the first kept user message is prefixed with a
/// short note so the model knows the history is partial. `request_history` starts a
/// compacted request with its summary message.
pub fn fit_to_budget(messages: Vec<Message>, budget_tokens: usize) -> (Vec<Message>, usize) {
    fit_keeping(messages, budget_tokens, 0)
}

/// `fit_to_budget` with the first `head` messages kept whatever their size (the
/// summary message a compacted request starts with): the cut is taken among the user
/// messages after them. `dropped` counts what was dropped, the head not included.
pub(crate) fn fit_keeping(messages: Vec<Message>, budget_tokens: usize, head: usize) -> (Vec<Message>, usize) {
    if budget_tokens == usize::MAX {
        return (messages, 0);
    }
    let budget_chars = budget_tokens.saturating_mul(CHARS_PER_TOKEN);
    let total: usize = messages.iter().map(message_chars).sum();
    if total <= budget_chars {
        return (messages, 0);
    }
    let Some(mut last_user) = messages.iter().rposition(|m| m.is_user_turn()) else {
        return (messages, 0);
    };
    if last_user < head {
        return (messages, 0); // only the head holds a user message: nothing to cut
    }
    last_user = last_user.max(head);
    // Earliest user message whose suffix (it and everything after, the head in front) fits; else the last user message, even if that alone is over budget.
    let head_chars: usize = messages[..head].iter().map(message_chars).sum();
    let mut suffix = total;
    let mut cut = last_user;
    for (i, m) in messages.iter().enumerate().take(last_user + 1) {
        if i >= head && m.is_user_turn() && head_chars + suffix <= budget_chars {
            cut = i;
            break;
        }
        suffix -= message_chars(m);
    }
    let dropped = cut - head;
    let mut rest = messages.into_iter();
    let mut kept: Vec<Message> = rest.by_ref().take(head).collect();
    kept.extend(rest.skip(dropped));
    if dropped > 0 {
        if let Some(first) = kept.get_mut(head) {
            first.content = format!(
                "[Note: {dropped} earlier messages were omitted to fit the context window.]\n\n{}",
                first.content
            );
        }
    }
    (kept, dropped)
}

/// The summary a compacted request starts with (compaction.md section 4): the
/// synthetic user message and the number of stored messages it covers.
#[derive(Debug, Clone, Copy)]
pub struct HistorySummary<'a> {
    pub message: &'a Message,
    pub upto: usize,
}

/// The history of a model request (compaction.md section 4): with a summary, that one
/// synthetic user message, then the stored messages from `upto` on; without one, every
/// stored message, as before. Repaired, then trimmed by `fit_to_budget` when still too
/// long (the summary counts, and stays while a user turn after it can go). The
/// synthetic message is never written to the session.
pub fn request_history(stored: &[Message], summary: Option<HistorySummary<'_>>, budget_tokens: usize) -> (Vec<Message>, usize) {
    match summary {
        None => fit_to_budget(sanitize_history(stored), budget_tokens),
        Some(s) => {
            let upto = s.upto.min(stored.len());
            let mut history = Vec::with_capacity(1 + stored.len() - upto);
            history.push(s.message.clone());
            history.extend(sanitize_history(&stored[upto..]));
            fit_keeping(history, budget_tokens, 1)
        }
    }
}

/// Tool groups in the order they are kept when the window is small: diagnosis first,
/// then changes, then the rest.
pub const GROUP_PRIORITY: [&str; 24] = ["system", "kernel", "services", "hardware", "skills", "tasks", "agent", "coders", "memory", "files", "web", "media", "calendar", "home", "kube", "seccheck", "security", "change", "desktop", "shell", "trace", "network", "router", "other"];

pub fn spec_chars(t: &crate::tool::ToolSpec) -> usize {
    t.name.len() + t.description.len() + t.input_schema.to_string().len() + 40
}

/// Words that make a tool group relevant to the request (English and Slovenian stems).
const GROUP_HINTS: [(&str, &[&str]); 23] = [
    // The agent's own todo list, plan mode and subagents (a "todo" of the owner's is a task too).
    ("agent", &["todo", "to-do", "checklist", " plan", " agent", "subagent", "sub-agent", " worker", "in parallel", "delegate", "načrt", "seznam opravil", "podagent", "vzporedno", "ticket", "workflow", "usage limit", "local model"]),
    // A programming job for a coding tool (coders.md section 4).
    ("coders", &["claude", "antigravity", "agy ", "opencode", "coding agent", "implement", "refactor", "write a function", "write the code", "add a test", "unit test", "code review", "fix the bug", "codebase", "source code", "repository", "changelog", "napiši", "refaktor", "popravi", "why is it slow", "why is my computer", "why did", "investigate", "since yesterday", "what filled", "zakaj je"]),
    ("tasks", &["remind", "schedule", "every day", "every morning", "every week", "tomorrow", "later", "in an hour", "in 10", "in 20", "in 30", "task", "to-do", "todo", "opomni", "jutri", "vsak dan", "naloga", "kasneje"]),
    ("desktop", &["open", "launch", "start ", "play", "pause", "stop", "music", "song", "video", "movie", "film", "vlc", "spotify", "youtube", "browser", "tab", "website", "web page", "http", "url", "click", "type ", "window", "editor", "vs code", "vscode", "kate", "intellij", "pycharm", "project", "line ", "clipboard", "copy", "paste", "volume", "louder", "quieter", "mute", "bluetooth", "wifi", "wi-fi", "vpn", "dark mode", "light mode", "notif", "screen", "this file", "terminal", "console", "konsole", "claude code", "signal", "slack", "write to", "send to", "type into", "message", "screen", "can you see", "look at", "reboot", "restart the computer", "suspend", "lock the", "lock my", "transcript", "export", "konzol", "napiši", "pošlji", "sporočil", "zaslon", "poglej", "odpri", "zaženi", "predvajaj", "ustavi", "pavz", "glasb", "pesem", "brskal", "zavih", "klikni", "okn", "projekt", "vrstic", "odložišč", "glasn", "utišaj", "temn"]),
    ("media", &["make an image", "generate an image", "picture of", "draw me", "illustration of", "read it aloud", "say it aloud", "transcribe", "what does this say", "text in this image", "text in the image", "text from the image", "read the text", "ocr", "narisi mi", "preberi na glas", "prepisi", "preberi besedilo"]),
    ("calendar", &["calendar", "event", "meeting", "schedule", "koledar", "dogodek", "sestanek"]),
    // The owner's home through Home Assistant (home-assistant.md section 5).
    ("home", &["home assistant", "light", "lamp", "heating", "thermostat", "radiator", "blind", "curtain", "garage", "front door", "the door", "alarm", "vacuum", "the lock", "unlock", "in the house", "at home", "luč", "svetil", "ogrevanj", "termostat", "rolet", "garaž", "sesalnik", "odkleni", "zakleni", "doma"]),
    // The owner's Kubernetes clusters (kubernetes.md section 6).
    ("kube", &["kubernetes", "k8s", "k3s", "kubectl", "cluster", " pods", "deployment", "namespace", "rollout", "gruč"]),
    // Checks of the owner's own repositories and sites (security-checks.md section 10).
    ("seccheck", &["security check", "security scan", "vulnerab", "leaked", "secrets file", "my repo", "my site", "audit my", "varnostni pregled", "ranljiv"]),
    ("security", &["alert", "opozoril", "intrud", "hack", "honeytoken", "attack", "breach", "malware", "rootkit", "suspicious", "vdor", "napad", "sumljiv"]),
    ("trace", &["trace", "latency", "ebpf", "syscall", "who is writing", "what is writing", "retransmit", "stutter", " lag", "zatika"]),
    ("network", &["on my network", "network threat", "mining", "who is talking", "what is blocked", "live connections", "v omrežju", "omrežju"]),
    ("router", &["router", "mikrotik", " lan ", "traffic", "block ip", "devices on my network", "usmerjev", "promet", "omrež"]),
    ("change", &["install", "uninstall", "package", "undo", "revert", "roll back", "namesti", "odstrani", "razveljav"]),
    ("shell", &["shell", "command", "bash", "script", "ukaz"]),
    // Added with `tools.declare: core` (agent-loop.md D.1): the groups a small model needs a tool of and would not search for.
    ("services", &["service", "systemd", "daemon", "is running", "is active", "storitev", "deluje"]),
    ("web", &["search the web", "web search", "on the web", "online", "internet", "google", "look up", "news", "poišči na spletu", "v spletu"]),
    ("kernel", &["kernel", "sysctl", "kernel module", "jedr"]),
    ("system", &["process", "disk space", "free space", "disk usage", "ip address", "listening port", "proces", "prostor na disku"]),
    ("hardware", &["battery", "audio device", "sound card", "disk health", "gpu", "temperature", "driver", "crash", "baterij", "temperatur"]),
    ("memory", &["remember", "recall", "we talked", "earlier conversation", "zapomni", "spomni"]),
    ("files", &["edit the file", "write a file", "create a file", "save to a file", "uredi datoteko", "ustvari datoteko"]),
    ("skills", &["skill", "veščin"]),
];

/// Groups the request mentions, in GROUP_PRIORITY order.
pub fn hinted_groups(text: &str) -> Vec<&'static str> {
    let t = format!(" {} ", text.to_lowercase());
    GROUP_PRIORITY.iter().copied().filter(|g| GROUP_HINTS.iter().any(|(hg, words)| hg == g && words.iter().any(|w| t.contains(w)))).collect()
}

/// Keep whole tool groups until the specs would exceed `share` of the context (small
/// local models drown in 50 tool schemas). Groups the request mentions (`hint`, the
/// latest user message) go first, then GROUP_PRIORITY order. Unknown window: all.
pub fn budget_tools(specs: Vec<crate::tool::ToolSpec>, context_tokens: usize, share: f64, hint: &str) -> Vec<crate::tool::ToolSpec> {
    budget_tools_with(specs, context_tokens, share, hint, crate::tools::group_of)
}

/// `budget_tools` with the group lookup as a parameter, so a test can name a group
/// the registry does not have.
fn budget_tools_with(
    specs: Vec<crate::tool::ToolSpec>,
    context_tokens: usize,
    share: f64,
    hint: &str,
    group_of: impl Fn(&str) -> &'static str,
) -> Vec<crate::tool::ToolSpec> {
    if context_tokens == 0 {
        return specs;
    }
    let total: usize = specs.iter().map(spec_chars).sum();
    let budget = (context_tokens as f64 * share) as usize * CHARS_PER_TOKEN;
    if total <= budget {
        return specs;
    }
    let boosted = hinted_groups(hint);
    let mut order: Vec<&str> = boosted.iter().copied().chain(GROUP_PRIORITY.iter().copied().filter(|g| !boosted.contains(g))).collect();
    // A group missing from GROUP_PRIORITY (a later stage forgot the list) is still a
    // candidate: after the known ones, in registry order.
    let groups: Vec<String> = specs.iter().map(|t| group_of(&t.name).to_string()).collect();
    for g in &groups {
        if !order.contains(&g.as_str()) {
            order.push(g);
        }
    }
    let mut kept_groups: Vec<&str> = Vec::new();
    let mut used = 0;
    for g in order {
        let size: usize = specs.iter().filter(|t| group_of(&t.name) == g).map(spec_chars).sum();
        if used + size > budget && !kept_groups.is_empty() {
            continue; // a later, smaller group may still fit
        }
        used += size;
        kept_groups.push(g);
    }
    // Keep the registry order so the prompt is stable between turns.
    specs.into_iter().filter(|t| kept_groups.contains(&group_of(&t.name))).collect()
}

#[cfg(test)]
mod tests;
