//! The owner's memory and the session digest stay out of an export (workflows.md section 33.4). Both are found only by the words KAgent
//! writes around them, at the start of a line, never by what they say. A block whose end is not there goes with everything after it.

use std::collections::BTreeSet;

use kagent_core::agent::children::{DIGEST_HEAD, JOB_HEAD, JOB_RULES, SUBAGENT_HEAD};
use kagent_core::agent::notes::HEADER;
use kagent_core::agent::recalled::RECALLED_LEAD;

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

/// The system text: the memory block ends where the subagent's own block starts.
pub fn system(text: &mut String, left: &mut BTreeSet<&'static str>) {
    if let Some(start) = line_start(text, HEADING) {
        cut(text, start, Some(&format!("\n{SUBAGENT_HEAD}")), left);
    }
}
