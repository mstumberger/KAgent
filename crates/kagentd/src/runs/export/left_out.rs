//! The owner's memory and the session digest stay out of an export (workflows.md section 33.4). Both are found only by the words KAgent
//! writes around them, at the start of a line, never by what they say. A block whose end is not there goes with everything after it.

use std::collections::BTreeSet;

use kagent_core::agent::children::{DIGEST_HEAD, JOB_HEAD, JOB_RULES, SUBAGENT_HEAD};
use kagent_core::agent::notes::HEADER;
use kagent_core::agent::project::PROJECT_ATTACHED;
use kagent_core::agent::recalled::RECALLED_LEAD;
use kagent_core::skills::library::INDEX_HEADING;
use kagent_core::workflow::prompt_log::SentPrompt;

use crate::memory::recall::HEADING;
use crate::memory::CODER_HEADING;

/// Where `mark` first stands at the start of a line.
fn line_start(text: &str, mark: &str) -> Option<usize> {
    text.match_indices(mark).map(|(i, _)| i).find(|&i| i == 0 || text.as_bytes()[i - 1] == b'\n')
}

/// Replace `text` from `start` to the last `end` after it (without one: to the end of the text) by a line for each block that stood there.
fn cut(text: &mut String, start: usize, end: Option<&str>, left: &mut BTreeSet<&'static str>) {
    let end = end.and_then(|mark| text[start..].rfind(mark)).map_or(text.len(), |i| start + i);
    let gone = &text[start..end];
    let mut lines = Vec::new();
    if line_start(gone, DIGEST_HEAD).is_some() {
        left.insert("digest");
        lines.push("[left out of the export: the digest of the conversation this run was started from]");
    }
    if [HEADING, CODER_HEADING, RECALLED_LEAD].iter().any(|mark| line_start(gone, mark).is_some()) {
        left.insert("memory");
        lines.push("[left out of the export: the owner's memory]");
    }
    let lines = lines.join("\n");
    text.replace_range(start..end, &lines);
}

/// A message of a worker: its brief (the digest and memory ahead of the job, a coder's memory behind it) or a note of recalled memories.
pub fn message(text: &mut String, left: &mut BTreeSet<&'static str>) {
    if let Some(start) = [DIGEST_HEAD, HEADING].iter().filter_map(|mark| line_start(text, mark)).min() {
        cut(text, start, Some(&format!("\n\n{JOB_HEAD}")), left);
    }
    if let Some(start) = line_start(text, CODER_HEADING) {
        cut(text, start, Some(&format!("\n\n{JOB_RULES}")), left);
    }
    // The note's header goes with it: the memories run to the end of the message.
    if let Some(lead) = line_start(text, RECALLED_LEAD) {
        let start = text[..lead].strip_suffix('\n').and_then(|t| t.strip_suffix(HEADER)).map_or(lead, str::len);
        cut(text, start, None, left);
    }
}

/// The system text keeps only the worker's own part: from the last `You are a subagent.` before the project block to that block.
/// Without the first nothing is kept.
pub fn system(text: &mut String, left: &mut BTreeSet<&'static str>) {
    let attached = format!("\n{PROJECT_ATTACHED}");
    let project = text.match_indices(&attached).next().and_then(|(at, _)| text[..at].rfind("\nProject: "));
    let end = project.unwrap_or(text.len());
    let start = text[..end].rmatch_indices(SUBAGENT_HEAD).map(|(i, _)| i).find(|&i| i == 0 || text.as_bytes()[i - 1] == b'\n').unwrap_or(end);
    let head = &text[..start];
    if !head.trim().is_empty() {
        left.insert("identity");
        if line_start(head, HEADING).is_some() {
            left.insert("memory");
        }
        if line_start(head, INDEX_HEADING).is_some() {
            left.insert("skills");
        }
    }
    if project.is_some() {
        left.insert("project");
    }
    *text = text[start..end].to_string();
}

/// The word of a name a stored request holds in `leftOut`.
pub fn word(name: &str) -> Option<&'static str> {
    ["digest", "identity", "memory", "project", "skills"].into_iter().find(|w| *w == name)
}

/// The cut of a whole request, before it is kept at rest (33.3).
pub fn prompt(sent: &mut SentPrompt) {
    let mut left: BTreeSet<&'static str> = sent.left_out.iter().filter_map(|n| word(n)).collect();
    system(&mut sent.system, &mut left);
    sent.messages.iter_mut().for_each(|m| message(&mut m.content, &mut left));
    sent.left_out = left.into_iter().map(String::from).collect();
}
