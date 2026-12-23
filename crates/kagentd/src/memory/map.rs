//! The memory map of the prompt (memory.md section 2): the lines of the folder `INDEX.md` maps (section 13.2), not the bodies, under a
//! character cap. The global map is the root `INDEX.md` without `projects/` and `core/`; the project map is the session's own project.
//! Pure: built from the memories in the hub with the functions that write the files, so no disk walk and no model.

use std::collections::BTreeMap;
use std::path::Path;

use chrono::NaiveDate;

use super::tree::{existing_project_files, index_line_capped, subfolder};
use super::{recall, today, Memory};

/// The line that opens the map in a prompt.
pub const MAP_HEADING: &str = "Memory map (one line per memory; the bodies are not here):";
/// The caps of one map in characters, headings and the last line included.
pub const GLOBAL_CHARS: usize = 1500;
pub const PROJECT_CHARS: usize = 1500;
/// For a window under 32,000 tokens (the small local model).
pub const SMALL_GLOBAL_CHARS: usize = 600;
pub const SMALL_PROJECT_CHARS: usize = 600;
/// The live voice context is capped as a whole (voice.md section 4).
pub const LIVE_GLOBAL_CHARS: usize = 400;
pub const LIVE_PROJECT_CHARS: usize = 400;
/// A description in the map is cut here, so one long one does not take the cap.
const DESCRIPTION_CHARS: usize = 160;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapCaps {
    pub global: usize,
    pub project: usize,
}

impl MapCaps {
    /// Smaller for a window under 32k tokens; an unknown window (0) gets the full caps, as `recall::Caps`.
    pub fn new(context_tokens: usize) -> Self {
        if context_tokens > 0 && context_tokens < recall::SMALL_WINDOW_TOKENS {
            Self { global: SMALL_GLOBAL_CHARS, project: SMALL_PROJECT_CHARS }
        } else {
            Self { global: GLOBAL_CHARS, project: PROJECT_CHARS }
        }
    }

    pub fn live() -> Self {
        Self { global: LIVE_GLOBAL_CHARS, project: LIVE_PROJECT_CHARS }
    }
}

/// One line of a map and where it sits.
struct Line {
    group: String,
    updated: NaiveDate,
    name: String,
    text: String,
}

fn line(group: String, m: &Memory) -> Line {
    Line { group, updated: m.updated, name: m.name.clone(), text: index_line_capped(m, DESCRIPTION_CHARS).trim_end().to_string() }
}

/// `fixed` lines, then the kept lines under a `## group` heading when the group is not empty; `left_out` lines dropped adds the last line.
fn render(fixed: &[String], lines: &[Line], keep: &[bool], left_out: usize) -> String {
    let mut out: Vec<String> = fixed.to_vec();
    let mut group: Option<&str> = None;
    for (l, _) in lines.iter().zip(keep).filter(|(_, k)| **k) {
        if !l.group.is_empty() && group != Some(l.group.as_str()) {
            out.push(format!("## {}", l.group));
        }
        group = Some(l.group.as_str());
        out.push(l.text.clone());
    }
    if left_out > 0 {
        out.push(format!("... and {left_out} more"));
    }
    out.join("\n")
}

/// The map within `cap` characters: over it the oldest-updated lines go first (a tie: the later name) and the last line counts them.
fn fit(fixed: &[String], lines: Vec<Line>, cap: usize) -> String {
    if cap == 0 || (fixed.is_empty() && lines.is_empty()) {
        return String::new();
    }
    let mut keep = vec![true; lines.len()];
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by(|&a, &b| lines[a].updated.cmp(&lines[b].updated).then_with(|| lines[b].name.cmp(&lines[a].name)));
    let mut left_out = 0;
    let mut text = render(fixed, &lines, &keep, 0);
    for i in order {
        if text.chars().count() <= cap {
            break;
        }
        keep[i] = false;
        left_out += 1;
        text = render(fixed, &lines, &keep, left_out);
    }
    recall::cut(&text, cap)
}

/// The global map: memories with no project, by folder (`people`, `feedback`, `machine`, `reference`), the core files left out.
fn global(all: &[Memory], cap: usize) -> String {
    let today = today();
    let mut groups: BTreeMap<String, Vec<&Memory>> = BTreeMap::new();
    for m in all.iter().filter(|m| !m.is_core() && m.recalled(today) && m.project.as_deref().is_none_or(|p| p.trim().is_empty())) {
        groups.entry(subfolder(false, m.r#type, None).display().to_string()).or_default().push(m);
    }
    let lines: Vec<Line> = groups
        .into_iter()
        .flat_map(|(folder, mut list)| {
            list.sort_by(|a, b| a.name.cmp(&b.name));
            list.into_iter().map(|m| line(folder.clone(), m)).collect::<Vec<_>>()
        })
        .collect();
    fit(&[], lines, cap)
}

/// The map of the session's own project: its heading, the files of the repository on one line, its memories.
fn project(all: &[Memory], project: &str, cap: usize, allowed: &dyn Fn(&Memory) -> bool) -> String {
    let today = today();
    let own = kagent_core::content_rule::canonical(project);
    let mut mems: Vec<&Memory> = all
        .iter()
        .filter(|m| !m.is_core() && m.recalled(today) && m.project.as_deref().is_some_and(|p| kagent_core::content_rule::canonical(p) == own) && allowed(m))
        .collect();
    mems.sort_by(|a, b| a.name.cmp(&b.name));
    let leaf = Path::new(project.trim()).file_name().and_then(|n| n.to_str()).unwrap_or(project.trim());
    let mut fixed = vec![format!("## Project {leaf}")];
    let files: Vec<&str> = existing_project_files(project.trim()).into_iter().map(|(rel, _)| rel).collect();
    if !files.is_empty() {
        fixed.push(format!("Files in the repository: {}", files.join(", ")));
    }
    if mems.is_empty() && files.is_empty() {
        return String::new();
    }
    fit(&fixed, mems.into_iter().map(|m| line(String::new(), m)).collect(), cap)
}

/// The map of a prompt: `MAP_HEADING`, the global map, then the project's when the session has one. `allowed` decides which memories
/// of the project may go in (the project rule). Empty when there is nothing to say.
pub fn memory_map(all: &[Memory], session_project: Option<&str>, caps: MapCaps, allowed: &dyn Fn(&Memory) -> bool) -> String {
    let session_project = session_project.map(str::trim).filter(|p| !p.is_empty());
    let parts: Vec<String> = [Some(global(all, caps.global)), session_project.map(|p| project(all, p, caps.project, allowed))]
        .into_iter()
        .flatten()
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return String::new();
    }
    format!("{MAP_HEADING}\n{}", parts.join("\n"))
}

impl super::MemoryHub {
    /// The map of the live voice context (voice.md section 4), built now from the store: the live model is checked by no project's
    /// rule, so only memories free of one go in (memory.md section 12.3). Empty while memory is off.
    pub fn live_map(&self, session_project: Option<&str>) -> String {
        if !self.enabled() {
            return String::new();
        }
        memory_map(&self.all(), session_project, MapCaps::live(), &|m| self.unruled(m))
    }

    /// The memory names of the live voice vocabulary (voice.md section 5): current topic memories free of a project's rule (the live
    /// model is checked by none), read through `all`, so a held one is never among them.
    pub fn voice_names(&self) -> Vec<String> {
        let today = today();
        self.all().iter().filter(|m| !m.is_core() && m.recalled(today) && self.unruled(m)).map(|m| m.name.clone()).collect()
    }
}

#[cfg(test)]
#[path = "map_tests.rs"]
mod tests;
