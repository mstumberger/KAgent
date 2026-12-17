//! Agent sessions (time-tracker.md section 11.2): the title, folder and times of Copilot CLI and desktop sessions (`workspace.yaml`) and of
//! Claude Code sessions (the `timestamp`, `cwd` and title fields of a `.jsonl`, the first and last 256 KiB). A message, a prompt or a tool
//! result is never kept: the structs below have no field for one.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use chrono::DateTime;
use serde::Deserialize;

use super::{Ctx, Item, Outcome};

const SOURCE: &str = "agents";
const EDGE: u64 = 256 << 10;

fn rfc(t: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(t.trim().trim_matches('"')).ok().map(|d| d.timestamp())
}

/// A Copilot `workspace.yaml` (flat `key: value` lines).
pub fn parse_copilot(id: &str, yaml: &str, from: i64, to: i64) -> Option<Item> {
    let get = |k: &str| yaml.lines().find_map(|l| l.strip_prefix(k).and_then(|r| r.strip_prefix(": "))).map(|v| v.trim().trim_matches(['"', '\'']).to_string()).unwrap_or_default();
    let (start, end) = (rfc(&get("created_at"))?, rfc(&get("updated_at"))?);
    if end < from || start >= to {
        return None;
    }
    let title = get("name");
    let title = if title.is_empty() { "Copilot session".to_string() } else { title };
    Some(Item::new(SOURCE, "session", format!("copilot:{id}"), start.max(from), end.min(to), title).folder(get("cwd")).detail(format!("Copilot {}", get("branch")).trim().to_string()))
}

/// The only fields of a Claude Code line that are read; serde skips everything else (the message) without keeping it.
#[derive(Deserialize, Default)]
struct Line {
    timestamp: Option<String>,
    cwd: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    summary: Option<String>,
    #[serde(rename = "aiTitle")]
    ai_title: Option<String>,
}

/// A Claude Code session from the lines at the start of the file and at its end. From documentation, not recorded.
pub fn parse_claude(id: &str, head: &str, tail: &str, from: i64, to: i64) -> Option<Item> {
    let lines = |t: &str| t.lines().filter_map(|l| serde_json::from_str::<Line>(l).ok()).collect::<Vec<_>>();
    let (h, t) = (lines(head), lines(tail));
    let start = h.iter().find_map(|l| l.timestamp.as_deref().and_then(rfc))?;
    let end = t.iter().rev().chain(h.iter().rev()).find_map(|l| l.timestamp.as_deref().and_then(rfc))?;
    if end < from || start >= to {
        return None;
    }
    let cwd = h.iter().chain(t.iter()).find_map(|l| l.cwd.clone()).unwrap_or_default();
    let title = t.iter().chain(h.iter()).find_map(|l| match l.kind.as_deref() {
        Some("summary") => l.summary.clone(),
        Some("ai-title") => l.ai_title.clone(),
        _ => None,
    });
    Some(Item::new(SOURCE, "session", format!("claude:{id}"), start.max(from), end.min(to), title.unwrap_or_else(|| "Claude Code session".into())).folder(cwd).detail("Claude Code"))
}

fn edges(path: &Path) -> Option<(String, String)> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut head = Vec::new();
    (&mut f).take(EDGE).read_to_end(&mut head).ok()?;
    let mut tail = Vec::new();
    if len > EDGE {
        f.seek(SeekFrom::Start(len.saturating_sub(EDGE).max(EDGE))).ok()?;
        f.take(EDGE).read_to_end(&mut tail).ok()?;
    }
    // A cut line at the edges does not parse and is skipped.
    Some((String::from_utf8_lossy(&head).into_owned(), String::from_utf8_lossy(&tail).into_owned()))
}

fn written_since(path: &Path, from: i64) -> bool {
    std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).is_some_and(|d| d.as_secs() as i64 >= from)
}

pub async fn collect(ctx: &Ctx<'_>) -> Outcome {
    let (copilot, claude) = (ctx.sys.at(".copilot/session-state"), ctx.sys.at(".claude/projects"));
    if !copilot.is_dir() && !claude.is_dir() {
        return Outcome::Unavailable("no agent session folder found (~/.copilot/session-state, ~/.claude/projects). IntelliJ's Copilot chat sessions are in a Java database that is not read".into());
    }
    let mut items = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&copilot) {
        for dir in rd.flatten().map(|e| e.path()) {
            let yaml = dir.join("workspace.yaml");
            if !written_since(&yaml, ctx.from) {
                continue;
            }
            let (Ok(text), Some(id)) = (std::fs::read_to_string(&yaml), dir.file_name().map(|n| n.to_string_lossy().into_owned())) else { continue };
            items.extend(parse_copilot(&id, &text, ctx.from, ctx.to));
        }
    }
    if let Ok(rd) = std::fs::read_dir(&claude) {
        for proj in rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
            let Ok(files) = std::fs::read_dir(&proj) else { continue };
            for f in files.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jsonl") && written_since(p, ctx.from)) {
                let id = f.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if let Some((head, tail)) = edges(&f) {
                    items.extend(parse_claude(&id, &head, &tail, ctx.from, ctx.to));
                }
            }
        }
    }
    items.sort_by_key(|i| i.start);
    Outcome::Items(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copilot_workspace_gives_title_folder_branch_and_times_only() {
        // Recorded shape: the keys of workspace.yaml, invented values.
        let yaml = "id: abc\ncwd: /work/proj\ngit_root: /work/proj\nbranch: KA-31-x\nuser_named: false\nsummary_count: 0\ncreated_at: 1970-01-12T13:46:40.000Z\nupdated_at: 1970-01-12T14:30:00.000Z\nname: Fix the parser\n";
        let i = parse_copilot("abc", yaml, 1_000_000, 1_086_400).unwrap();
        assert_eq!((i.start, i.end, i.title.as_str(), i.folder.as_str(), i.detail.as_str()), (1_000_000, 1_002_600, "Fix the parser", "/work/proj", "Copilot KA-31-x"));
        assert!(parse_copilot("abc", yaml, 2_000_000, 2_086_400).is_none(), "another day");
    }

    #[test]
    fn a_claude_session_gives_times_folder_and_a_title_never_a_message() {
        // From documentation, not recorded: the field names of a Claude Code .jsonl, invented values.
        let head = "{\"type\":\"user\",\"timestamp\":\"1970-01-12T13:46:40Z\",\"cwd\":\"/work/proj\",\"message\":{\"content\":\"THE SECRET PROMPT\"}}\n";
        let tail = "{\"type\":\"assistant\",\"timestamp\":\"1970-01-12T14:00:00Z\",\"message\":{\"content\":\"THE SECRET ANSWER\"}}\n{\"type\":\"summary\",\"summary\":\"Parser work\"}\n";
        let i = parse_claude("s1", head, tail, 1_000_000, 1_086_400).unwrap();
        assert_eq!((i.start, i.end, i.title.as_str(), i.folder.as_str()), (1_000_000, 1_000_800, "Parser work", "/work/proj"));
        let all = format!("{} {} {} {}", i.title, i.detail, i.folder, i.key);
        assert!(!all.contains("SECRET"), "{all}");
        assert_eq!(parse_claude("s1", head, "", 1_000_000, 1_086_400).unwrap().title, "Claude Code session");
    }

    #[tokio::test]
    async fn no_session_folder_is_not_available() {
        let dir = tempfile::tempdir().unwrap();
        let sys = super::super::sys::Sys { home: dir.path().into(), path: None, timeout: std::time::Duration::from_secs(1) };
        let cfg = crate::tracker::settings::TrackerSection::default();
        assert!(matches!(collect(&Ctx { sys: &sys, cfg: &cfg, from: 0, to: 1 }).await, Outcome::Unavailable(m) if m.contains("Nitrite") || m.contains("Java")));
    }
}
